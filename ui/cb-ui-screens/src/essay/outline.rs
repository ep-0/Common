//! The headings of the essay, in the side panel's Outline part. A click goes to one; dragging it, or Alt+Up and Alt+Down,
//! moves everything under it.

use cb_richtext::BlockId;
use cb_richtext::edit::Section;
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_richtext::RichTextView;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AppContext as _, Context, DragMoveEvent, Entity, EntityId, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Pixels, Point, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window, div,
};

use super::EssayScreen;

/// The height of a row. They are all the same, so where something is dropped follows from how far down it is.
const ROW: f32 = 28.;
/// How much further in a deeper heading stands.
const STEP: f32 = 14.;

pub struct Outline {
    essay: WeakEntity<EssayScreen>,
    editor: Entity<RichTextView>,
    /// The row a heading that is being dragged would stand before.
    landing: Option<usize>,
}

/// A heading on its way to another place.
struct Dragged {
    /// The editor it is in. In another one the same id is another heading.
    of: EntityId,
    heading: BlockId,
}

/// What is seen of it under the pointer.
struct DraggedHeading(SharedString);

impl Render for DraggedHeading {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(260.))
            .px(px(10.))
            .py(px(4.))
            .rounded(px(6.))
            .border_1()
            .border_color(c(colors::BORDER_STRONG))
            .bg(c(colors::POPOVER))
            .text_size(px(13.))
            .text_color(c(colors::TEXT))
            .truncate()
            .child(self.0.clone())
    }
}

impl Outline {
    pub(super) fn new(essay: WeakEntity<EssayScreen>, editor: Entity<RichTextView>, _cx: &mut Context<Self>) -> Self {
        Outline { essay, editor, landing: None }
    }

    /// Its part of the side panel was opened, or the text changed while it is open.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        // The headings are read from the text whenever they are drawn.
        cx.notify();
    }

    /// The rows the section under `heading` can be put before. The last one is the end of the text.
    fn landings(&self, heading: BlockId, rows: &[Section], cx: &Context<Self>) -> Vec<usize> {
        let row = |place: Option<BlockId>| match place {
            Some(id) => rows.iter().position(|r| r.heading == id),
            None => Some(rows.len()),
        };
        self.editor.read(cx).editor.places_for(heading).into_iter().filter_map(row).collect()
    }

    /// The place nearest to the pointer, which the line shows. None where the section is already.
    fn drag_over(&mut self, e: &DragMoveEvent<Dragged>, cx: &mut Context<Self>) {
        let &Dragged { of, heading } = e.drag(cx);
        let rows = self.editor.read(cx).editor.sections();
        let down = (e.event.position.y - e.bounds.top()) / px(ROW);
        let near = |row: &usize| ((*row as f32 - down).abs() * 100.) as i32;
        let is_over = of == self.editor.entity_id() && e.bounds.contains(&e.event.position);
        let landing = is_over.then(|| self.landings(heading, &rows, cx).into_iter().min_by_key(near));
        let landing = landing.flatten().filter(|row| !self.is_there(heading, *row, &rows));
        if self.landing != landing {
            self.landing = landing;
            cx.notify();
        }
    }

    /// Whether the section under `heading` begins or ends at this row.
    fn is_there(&self, heading: BlockId, row: usize, rows: &[Section]) -> bool {
        let Some(own) = rows.iter().position(|r| r.heading == heading) else { return true };
        let after = rows[own + 1..].iter().position(|r| r.level <= rows[own].level).map_or(rows.len(), |n| own + 1 + n);
        row == own || row == after
    }

    fn drop_here(&mut self, &Dragged { of, heading }: &Dragged, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.landing.take().filter(|_| of == self.editor.entity_id()) else { return };
        let before = self.editor.read(cx).editor.sections().get(row).map(|r| r.heading);
        self.editor.update(cx, |v, cx| v.move_section(heading, before, window, cx));
        cx.notify();
    }

    fn go_to(&self, heading: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |v, cx| v.go_to_block(heading, window, cx));
        self.essay.update(cx, |e, cx| e.uncover_text(cx)).ok();
    }

    /// Alt+Up and Alt+Down on a heading.
    fn key(&mut self, heading: BlockId, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let down = match e.keystroke.key.as_str() {
            "up" => false,
            "down" => true,
            _ => return,
        };
        if e.keystroke.modifiers.alt {
            cx.stop_propagation();
            self.editor.update(cx, |v, cx| v.shift_section(heading, down, window, cx));
        }
    }

    fn row(&self, r: &Section, on: bool, indent: f32, can_move: bool, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let heading = r.heading;
        let text: SharedString = if r.text.is_empty() { "Untitled".into() } else { r.text.clone().into() };
        let ghost = text.clone();
        let color = match (on, r.text.is_empty()) {
            (true, _) => colors::TEXT_STRONG,
            (_, true) => colors::TEXT_MUTED,
            _ => colors::TEXT_NAV,
        };
        let row = shell::pressable(div().id(("heading", heading.0)), Role::Button, text.clone())
            .aria_selected(on)
            .h(px(ROW))
            .flex_none()
            .pl(px(8. + indent))
            .pr(px(8.))
            .flex()
            .items_center()
            .rounded(px(6.))
            .text_size(px(13.))
            .text_color(c(color))
            .hover(|s| s.bg(c(colors::HOVER)))
            .child(div().min_w_0().truncate().child(text))
            .on_click(cx.listener(move |s, _, window, cx| s.go_to(heading, window, cx)));
        let row = if on { row.bg(c(colors::HOVER)) } else { row };
        if !can_move {
            return row;
        }
        row.aria_keyshortcuts("Alt+ArrowUp Alt+ArrowDown")
            .tooltip(|window, cx| Tooltip::new("Drag to move this section, or press Alt+Up or Alt+Down").build(window, cx))
            .on_key_down(cx.listener(move |s, e: &KeyDownEvent, window, cx| s.key(heading, e, window, cx)))
            .on_drag(Dragged { of: self.editor.entity_id(), heading }, move |_, _: Point<Pixels>, _, cx| {
                cx.new(|_| DraggedHeading(ghost.clone()))
            })
    }
}

impl Render for Outline {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = self.editor.read(cx);
        let (rows, here, fixed) = (view.editor.sections(), view.editor.section_at_caret(), view.read_only);
        if rows.iter().all(|r| r.level == 0) {
            return shell::muted("Headings appear here as you write them.").into_any_element();
        }
        let top = rows.iter().map(|r| r.level).min().unwrap_or(0);
        let indent = |r: &Section| f32::from(r.level - top) * STEP;
        let line = self.landing.filter(|_| cx.has_active_drag()).map(|row| {
            // As far in as the heading it goes before, or as the last one.
            let beside = rows.get(row).or(rows.last()).map_or(0., indent);
            div()
                .absolute()
                .top(px(row as f32 * ROW - 1.))
                .left(px(8. + beside))
                .right(px(8.))
                .h(px(2.))
                .rounded(px(1.))
                .bg(c(colors::SELECTED_BAR))
        });
        let list: Vec<_> =
            rows.iter().map(|r| self.row(r, here == Some(r.heading), indent(r), r.movable && !fixed, cx)).collect();
        div()
            .id("outline")
            .role(Role::List)
            .aria_label("Outline")
            .relative()
            .flex()
            .flex_col()
            // Room to drop something after the last heading.
            .pb(px(12.))
            .on_drag_move(cx.listener(|s, e: &DragMoveEvent<Dragged>, _, cx| s.drag_over(e, cx)))
            .on_drop(cx.listener(|s, d: &Dragged, window, cx| s.drop_here(d, window, cx)))
            .children(list)
            .children(line)
            .into_any_element()
    }
}
