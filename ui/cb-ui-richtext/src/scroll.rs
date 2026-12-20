//! The whole text as a scroll bar sees it. The view itself only knows which paragraph is at the top of the page; the bar
//! wants to know how much there is above and below it, in pixels. Paragraphs that were never drawn have an estimated
//! height, so this is as exact as it needs to be and no more.

use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::component::scroll::ScrollbarHandle;
use gpui_kit::{Bounds, Pixels, Point, Size, point, px, size};

use crate::Shared;

/// While the bar is dragged the heights stay as they were, or it would slip away under the pointer.
#[derive(Default, Clone, Copy, PartialEq)]
enum Drag {
    #[default]
    No,
    Held,
    /// It was let go, and the text has not been drawn where it was then.
    LetGo,
}

#[derive(Default)]
pub(crate) struct Reach {
    /// Of each paragraph, as it was last drawn.
    heights: Vec<Pixels>,
    drag: Drag,
    above: Pixels,
    /// How far down it goes.
    most: Pixels,
    /// How far down the text is to be when it is drawn next.
    pub asked: Option<Pixels>,
    /// It went where it was asked to go, and nobody was told yet.
    pub moved: bool,
}

impl Reach {
    /// Whether this far down is as far as it goes.
    pub fn is_end(&self, down: Pixels) -> bool {
        self.most > Pixels::ZERO && down >= self.most - px(0.5)
    }

    /// The paragraph that is so far down, and how much of it is above that place.
    pub fn find(&self, mut down: Pixels) -> (usize, Pixels) {
        let last = self.heights.len().saturating_sub(1);
        for (ix, height) in self.heights.iter().enumerate() {
            if down < *height || ix == last {
                return (ix, down);
            }
            down -= *height;
        }
        (0, down)
    }

    /// The text was laid out, with `offset` of the paragraph `ix` above the edge of the page.
    pub fn drawn(&mut self, heights: Vec<Pixels>, ix: usize, offset: Pixels, top: Pixels, page: Size<Pixels>) {
        // The last line is as far up as it goes, whatever the heights are that the bar is dragged by.
        let at_end = heights[ix..].iter().fold(-offset, |sum, h| sum + *h) <= page.height * 0.5 + px(0.5);
        if self.drag != Drag::Held || self.heights.len() != heights.len() {
            self.heights = heights;
            self.drag = Drag::No;
        }
        let sum = |part: &[Pixels]| part.iter().fold(top, |sum, h| sum + *h);
        self.above = (sum(&self.heights[..ix]) + offset).max(Pixels::ZERO);
        // The last line can go up to the middle of the page. A text that is in sight as a whole has no need to.
        let text = sum(&self.heights);
        let fits = self.above == Pixels::ZERO && text <= page.height;
        self.most = if fits { Pixels::ZERO } else { (text - page.height * 0.5).max(self.above) };
        if at_end {
            self.above = self.most;
        }
    }
}

/// Moves the text of a `RichTextView`, see `RichTextView::scroll_handle`.
#[derive(Clone)]
pub struct TextScroll(Rc<RefCell<Shared>>);

impl TextScroll {
    pub(crate) fn new(shared: Rc<RefCell<Shared>>) -> Self {
        TextScroll(shared)
    }
}

impl ScrollbarHandle for TextScroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.0.borrow().bounds.unwrap_or_default()
    }

    fn offset(&self) -> Point<Pixels> {
        let reach = &self.0.borrow().reach;
        point(Pixels::ZERO, -reach.asked.unwrap_or(reach.above))
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        let mut shared = self.0.borrow_mut();
        shared.reach.asked = Some((-offset.y).min(shared.reach.most).max(Pixels::ZERO));
    }

    fn content_size(&self) -> Size<Pixels> {
        let shared = self.0.borrow();
        let page = shared.bounds.unwrap_or_default().size;
        size(page.width, page.height + shared.reach.most)
    }

    fn start_drag(&self) {
        self.0.borrow_mut().reach.drag = Drag::Held;
    }

    fn end_drag(&self) {
        self.0.borrow_mut().reach.drag = Drag::LetGo;
    }
}
