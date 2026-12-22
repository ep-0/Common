//! What stands beside the text: each thing level with the line it belongs to, and below the one before it where both
//! would not fit. It has to be drawn after the text, whose lines it looks for.

use cb_richtext::{Affinity, BlockId};
use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, Entity, GlobalElementId, InspectorElementId, LayoutId, Pixels, Style, Window, point, px, relative, size,
};

use crate::RichTextView;

/// `things`: each with the place in the text it belongs to. One whose paragraph is not on the page is not drawn.
pub fn beside_text(text: &Entity<RichTextView>, things: Vec<(BlockId, usize, Thing)>) -> BesideText {
    BesideText { text: text.clone(), things, under: false, held: None, tall: px(22.), gap: GAP }
}

/// What stands beside a place in the text.
pub enum Thing {
    There(AnyElement),
    /// Made only when its paragraph is on the page, for things of which a long text has hundreds.
    Made(Box<dyn FnOnce() -> AnyElement>),
}

/// Between two of them.
const GAP: Pixels = px(10.);

pub struct BesideText {
    text: Entity<RichTextView>,
    things: Vec<(BlockId, usize, Thing)>,
    under: bool,
    held: Option<usize>,
    /// How high the first line of each is.
    tall: Pixels,
    gap: Pixels,
}

impl BesideText {
    /// Each is a line or two that are so high, and they may stand as close as the lines of the text.
    pub fn close(mut self, tall: Pixels) -> Self {
        (self.tall, self.gap) = (tall, px(0.));
        self
    }

    /// Each under its line and not level with it, because it lies over the text. None goes over the end of the page.
    pub fn under(mut self) -> Self {
        self.under = true;
        self
    }

    /// The thing with this number somebody is typing in: it stays at the edge of the page when its line is further up or
    /// down, because the keyboard goes elsewhere when it is not drawn.
    pub fn holding(mut self, number: Option<usize>) -> Self {
        self.held = number;
        self
    }

    /// The edge of the page where a paragraph that is not on it is nearest.
    fn edge(&self, block: BlockId, page: Bounds<Pixels>, cx: &App) -> Pixels {
        let view = self.text.read(cx);
        let first = view.shared.borrow().visible.first().map(|v| v.ix);
        if view.editor.doc.index_of(block) < first { page.top() } else { page.bottom() }
    }

    /// How far down the line begins that has this place, or the next one.
    fn line(&self, block: BlockId, offset: usize, cx: &App) -> Option<Pixels> {
        let view = self.text.read(cx);
        let sh = view.shared.borrow();
        let placed = sh.placed(block)?;
        let l = &placed.layout;
        let offset = offset.min(l.text.len());
        let row = l.rows.get(l.row_for(offset, Affinity::Downstream))?;
        // The small letters of a remark are level with the larger ones of the text.
        let down = if self.under { l.m.line_height + px(4.) } else { ((l.m.line_height - self.tall) / 2.).max(px(0.)) };
        Some(placed.origin.y + l.text_origin.y + row.y + down)
    }
}

impl Element for BesideText {
    type RequestLayoutState = ();
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let style = Style { size: size(relative(1.).into(), relative(1.).into()), ..Style::default() };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        let things = std::mem::take(&mut self.things);
        let place = |(number, (block, offset, thing)): (usize, (BlockId, usize, Thing))| {
            let held = self.held == Some(number);
            let line = self.line(block, offset, cx).or_else(|| held.then(|| self.edge(block, bounds, cx)))?;
            let el = match thing {
                Thing::There(el) => el,
                Thing::Made(make) => make(),
            };
            Some((line, held, el))
        };
        let mut things: Vec<(Pixels, bool, AnyElement)> = things.into_iter().enumerate().filter_map(place).collect();
        things.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        let room = size(AvailableSpace::Definite(bounds.size.width), AvailableSpace::MinContent);
        let mut free = None;
        let mut drawn = Vec::with_capacity(things.len());
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (line, held, mut el) in things {
                let height = el.layout_as_root(room, window, cx).height;
                let y = free.map_or(line, |free: Pixels| free.max(line));
                let y = if self.under || held { y.min(bounds.bottom() - height - GAP).max(bounds.top()) } else { y };
                el.prepaint_at(point(bounds.origin.x, y), window, cx);
                free = Some(y + height + self.gap);
                drawn.push(el);
            }
        });
        drawn
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        drawn: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for el in drawn {
                el.paint(window, cx);
            }
        });
    }
}
