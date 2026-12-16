// Compile probe: WYSIWYG essay editor primitives on gpui-kit 1.0.0 / gpui 0.3.0.
// Proves the names and signatures used by the research note exist. Not meant to run.
#![allow(dead_code, unused_variables)]

use std::{cell::RefCell, collections::HashMap, ops::Range, rc::Rc, time::Duration};

use gpui_kit::base::input::CursorBlink;
use gpui_kit::base::text::editor_host::{
    BlockNode, Caret, CaretAffinity, ColumnAlign, FlowPosition, InlineNode, LeafGeometry, LinkMark,
    Paragraph, RenderContext, Span, Table, TextMark, collect_leaf_geometry, parse_markdown,
};
use gpui_kit::base::{TextViewStyle, Theme, UndoHistory};
use gpui_kit::*;

actions!(rich_probe, [ToggleBold, ZoomIn, Undo2]);

type Geometry = Rc<RefCell<HashMap<u64, LeafGeometry>>>;

#[derive(Clone)]
struct Snapshot {
    text: String,
}

struct RichEditor {
    focus: FocusHandle,
    blocks: Vec<(u64, BlockNode)>,
    list: ListState,
    geometry: Geometry,
    caret_leaf: u64,
    caret: Caret,
    marked: Option<Range<usize>>,
    history: UndoHistory<Snapshot>,
    zoom: f32,
    _subs: Vec<Subscription>,
}

fn para(key: u64, text: &str, bold: Range<usize>) -> Paragraph {
    let mut p = Paragraph::default();
    p.push(InlineNode::new(text.to_string()).marks(vec![
        (bold, TextMark::default().bold()),
    ]));
    p.with_leaf_key(key)
}

impl RichEditor {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let parsed: Vec<BlockNode> =
            parse_markdown("# T\n\nHello *world*\n\n- a\n- b\n", Default::default())
                .unwrap_or_default();
        let span: Option<Span> = parsed.first().and_then(|b| b.span());
        let link = LinkMark { url: "https://example.com".into(), ..Default::default() };
        let marks = TextMark::default().italic().underline().strikethrough().link(link);
        let blocks = vec![
            (1, BlockNode::Heading { level: 1, children: para(1, "Title", 0..5), span: None }),
            (2, BlockNode::Paragraph(para(2, "Body text here", 0..4))),
            (
                3,
                BlockNode::List {
                    children: vec![BlockNode::ListItem {
                        children: vec![BlockNode::Paragraph(para(3, "item", 0..0))],
                        spread: false,
                        checked: Some(false),
                        task_marker: None,
                        span: None,
                    }],
                    ordered: false,
                    start: None,
                    span: None,
                },
            ),
            (4, BlockNode::Blockquote { children: vec![BlockNode::Paragraph(para(4, "q", 0..0))], span: None }),
            (5, BlockNode::HorizontalRule { span: None }),
            (
                6,
                BlockNode::Table(Table::new(
                    vec![vec![para(6, "a", 0..0), para(7, "b", 0..0)]],
                    vec![ColumnAlign::None, ColumnAlign::Right],
                )),
            ),
        ];
        let list = ListState::new(blocks.len(), ListAlignment::Top, px(800.))
            .with_uniform_item_height(px(28.));
        list.splice(1..2, 1);
        list.remeasure_items(0..1);
        list.scroll_to_reveal_item(2);
        let _b: Option<Bounds<Pixels>> = list.bounds_for_item(0);

        let subs = vec![
            cx.on_focus(&focus, window, |this: &mut Self, window, cx| cx.notify()),
            cx.on_blur(&focus, window, |this: &mut Self, window, cx| cx.notify()),
            cx.observe_window_activation(window, |this: &mut Self, window, cx| cx.notify()),
        ];
        let blink: CursorBlink = Theme::global(cx).cursor_blink;
        let _interval: Option<Duration> = blink.interval();

        Self {
            focus,
            blocks,
            list,
            geometry: Geometry::default(),
            caret_leaf: 2,
            caret: Caret { index: 0, affinity: CaretAffinity::Downstream },
            marked: None,
            history: UndoHistory::new().group_interval(Duration::from_millis(600)),
            zoom: 1.0,
            _subs: subs,
        }
    }

    fn toggle_bold(&mut self, _: &ToggleBold, window: &mut Window, cx: &mut Context<Self>) {
        self.history.push(Snapshot { text: String::new() });
        if let Some(changes) = self.history.undo() {}
        // Reprojecting one block: replace the BlockNode, tell the list its height may change.
        self.blocks[1].1 = BlockNode::Paragraph(para(2, "Body text here", 0..9));
        self.list.remeasure_items(1..2);
        window.notify_text_input_changed(&self.focus);
        window.invalidate_character_coordinates();
        cx.notify();
    }

    fn click(&mut self, position: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let geometry = self.geometry.borrow();
        // nearest leaf by vertical distance, then the caret inside it
        if let Some((key, leaf)) = geometry.iter().min_by(|a, b| {
            let d = |g: &LeafGeometry| (g.bounds().center().y - position.y).abs();
            d(a.1).partial_cmp(&d(b.1)).unwrap_or(std::cmp::Ordering::Equal)
        }) {
            let caret = leaf.caret_for_position(position);
            let top: Point<Pixels> = leaf.position_for_caret(caret);
            let index: usize = leaf.index_for_position(position);
            let _atom: Option<Range<usize>> = leaf.atom_at(position);
            self.caret_leaf = *key;
            self.caret = caret;
        }
        drop(geometry);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn copy_rich(&self, cx: &mut App) {
        let md = "**bold**".to_string();
        cx.write_to_clipboard(ClipboardItem::new_string_with_json_metadata("bold".into(), md));
        if let Some(item) = cx.read_from_clipboard() {
            let _plain: Option<String> = item.text();
            for entry in item.entries() {
                if let ClipboardEntry::String(s) = entry {
                    let _md: Option<String> = s.metadata_json::<String>();
                }
            }
        }
    }

    // Raw text-system primitives, for a fully custom paragraph element.
    fn shape(window: &mut Window, text: &str) -> Result<()> {
        let body = font("Georgia");
        let runs = vec![
            TextRun {
                len: 4,
                font: body.clone().bold(),
                color: hsla(0., 0., 0., 1.),
                background_color: None,
                underline: Some(UnderlineStyle { thickness: px(1.), color: None, wavy: true }),
                strikethrough: None,
            },
            TextRun {
                len: text.len() - 4,
                font: body,
                color: hsla(0., 0., 0., 1.),
                background_color: None,
                underline: None,
                strikethrough: Some(StrikethroughStyle { thickness: px(1.), color: None }),
            },
        ];
        // One font size per call: a heading is shaped as its own call at its own size.
        let lines = window
            .text_system()
            .shape_text(SharedString::from(text.to_string()), px(28.), &runs, Some(px(600.)), None)?;
        for line in &lines {
            let line_height = px(36.);
            let p: Option<Point<Pixels>> = line.position_for_index(2, line_height);
            let hit: Result<usize, usize> = line.index_for_position(point(px(5.), px(5.)), line_height);
            let rows = line.wrap_boundaries().len() + 1;
            let _size: Size<Pixels> = line.size(line_height);
            let _fs: Pixels = line.font_size();
        }
        let single = window.text_system().shape_line("one line".into(), px(17.), &runs[1..], None);
        let _x: Pixels = single.x_for_index(3);
        let _ix: usize = single.closest_index_for_x(px(10.));
        Ok(())
    }
}

impl Focusable for RichEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl EntityInputHandler for RichEditor {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        None
    }
    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: 0..0, reversed: false })
    }
    fn marked_text_range(&self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone()
    }
    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.marked = None;
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = Some(0..new_text.encode_utf16().count());
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let geometry = self.geometry.borrow();
        let leaf = geometry.get(&self.caret_leaf)?;
        let top = leaf.position_for_caret(self.caret);
        Some(Bounds::new(top, size(px(1.), leaf.caret_height())))
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

/// Root element: prepaints the virtualized list inside a geometry-collection scope,
/// then paints caret / spell underlines and installs the IME handler.
struct EditorRoot {
    view: Entity<RichEditor>,
    child: Option<AnyElement>,
    selection: HashMap<u64, Vec<(Range<usize>, Hsla)>>,
    geometry: Geometry,
    focus: FocusHandle,
    caret: (u64, Caret),
}

impl Element for EditorRoot {
    type RequestLayoutState = AnyElement;
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, AnyElement) {
        let mut child = self.child.take().expect("child");
        (child.request_layout(window, cx), child)
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut AnyElement,
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        let decorations = std::mem::take(&mut self.selection);
        let (_, leaves) = collect_leaf_geometry(decorations, || child.prepaint(window, cx));
        *self.geometry.borrow_mut() = leaves;
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        child: &mut AnyElement,
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        child.paint(window, cx);
        window.set_cursor_style(CursorStyle::IBeam, hitbox);
        let geometry = self.geometry.borrow();
        if let Some(leaf) = geometry.get(&self.caret.0) {
            let top = leaf.position_for_caret(self.caret.1);
            window.paint_quad(fill(Bounds::new(top, size(px(1.5), leaf.caret_height())), hsla(0., 0., 0., 1.)));
            // spell-check squiggle under bytes 0..4 of this leaf
            let a = leaf.position_for_index(0);
            let b = leaf.position_for_caret(Caret::upstream(4));
            window.paint_underline(
                point(a.x, a.y + leaf.line_height() - px(3.)),
                b.x - a.x,
                &UnderlineStyle { thickness: px(1.), color: Some(hsla(0., 0.8, 0.5, 1.)), wavy: true },
            );
        }
        drop(geometry);
        window.handle_input(&self.focus, ElementInputHandler::new(bounds, self.view.clone()), cx);
        let view = self.view.clone();
        let hitbox = hitbox.clone();
        window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && e.button == MouseButton::Left && hitbox.is_hovered(window) {
                view.update(cx, |v, cx| v.click(e.position, window, cx));
            }
        });
        window.on_mouse_event(move |e: &MouseMoveEvent, _phase, _window, _cx| {
            let _dragging = e.dragging();
        });
    }
}


impl Render for RichEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let zoom = self.zoom;
        let style = TextViewStyle::default().with_heading(move |level| match level {
            1 => StyleRefinement::default().text_size(px(32. * zoom)),
            2 => StyleRefinement::default().text_size(px(25. * zoom)),
            _ => StyleRefinement::default(),
        });
        let rcx = RenderContext::from_app(cx)
            .with_style(style)
            .with_body_font_size(px(17. * zoom))
            .with_foreground_ranges(2, vec![(0..4, hsla(0.6, 0.5, 0.4, 1.))])
            .on_link_click(|url, _ev, _window, _cx| {});
        let blocks = self.blocks.clone();
        let count = blocks.len();
        let body = list(self.list.clone(), move |ix, window, cx| {
            let refs: Vec<&BlockNode> = blocks.iter().map(|(_, b)| b).collect();
            let flow = FlowPosition::at(&refs, ix, ix + 1 == count);
            blocks[ix].1.render_with_id(("essay-block", blocks[ix].0), flow, &rcx, window, cx)
        })
        .size_full()
        .into_any_element();
        let mut selection = HashMap::new();
        selection.insert(2u64, vec![(0..4, hsla(0.6, 0.6, 0.8, 0.5))]);
        div()
            .key_context("RichEditor")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::toggle_bold))
            .size_full()
            .child(EditorRoot {
                view: cx.entity(),
                child: Some(body),
                selection,
                geometry: self.geometry.clone(),
                focus: self.focus.clone(),
                caret: (self.caret_leaf, self.caret),
            })
    }
}

fn main() {
    gpui_kit::application().run(|cx| {
        gpui_kit::init(cx);
        cx.bind_keys([KeyBinding::new("ctrl-b", ToggleBold, Some("RichEditor"))]);
        gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
            cx.new(|cx| RichEditor::new(window, cx))
        })
        .detach_and_log_err(cx);
    });
}
