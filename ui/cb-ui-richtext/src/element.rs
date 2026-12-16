//! The document element: virtualized layout of visible blocks (anchor-based scrolling), then
//! paint of selection, text, list markers, quote bars, rules, code backgrounds and the caret.

use std::rc::Rc;

use gpui_kit::{
    App, BorderStyle, Bounds, ContentMask, CursorStyle, DispatchPhase, Element, ElementId, ElementInputHandler, Entity,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, SharedString, Style, TextAlign, TextRun, Window, fill, font,
    point, px, relative, size,
};

use super::layout::{ITEM_INDENT, Piece, QUOTE_INDENT, slice_runs};
use super::{Placed, RichTextView, ScrollAnchor};
use cb_richtext::{Container, ListKind};

/// Horizontal page margin around the text column (unzoomed).
const MARGIN: f32 = 48.0;
/// Top padding above the first block.
const TOP: f32 = 32.0;

pub struct DocElement {
    pub view: Entity<RichTextView>,
}

pub struct Prepaint {
    hitbox: Hitbox,
    column_x: Pixels,
}

impl Element for DocElement {
    type RequestLayoutState = ();
    type PrepaintState = Prepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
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
    ) -> Prepaint {
        let view = self.view.read(cx);
        let t = &view.typography;
        let blocks = &view.editor.doc.blocks;
        let z = t.zoom;
        let width = (bounds.size.width - px(2. * MARGIN * z)).min(px(t.measure * z)).max(px(120.));
        let column_x = bounds.origin.x + ((bounds.size.width - width) / 2.).max(px(0.));
        let mut sh = view.shared.borrow_mut();
        sh.bounds = Some(bounds);
        sh.column_width = Some(width);

        let n = blocks.len();
        let ix_of = |id| blocks.iter().position(|b| b.id == id);
        let mut anchor = sh.scroll.unwrap_or(ScrollAnchor { block: blocks[0].id, offset: px(-TOP * z) });
        let mut ix = ix_of(anchor.block).unwrap_or(0);

        // Autoscroll: keep the caret row inside the viewport.
        if std::mem::take(&mut sh.autoscroll) {
            let head = view.editor.selection().head;
            if let Some(cix) = ix_of(head.block) {
                let cl = sh.layout(&blocks[cix], width, t, &view.palette, window);
                let row_y = cl.text_origin.y + cl.position(head.offset, view.affinity).y;
                let lh = cl.m.line_height;
                let near = sh.visible.first().map_or(0, |v| v.ix).saturating_sub(1)..=sh.visible.last().map_or(0, |v| v.ix) + 1;
                if !near.contains(&cix) {
                    // Far jump (Ctrl+End, find): put the caret a third of the way down.
                    anchor = ScrollAnchor { block: head.block, offset: row_y - bounds.size.height / 3. };
                    ix = cix;
                } else {
                    // caret y relative to the viewport top, summing heights between anchor and caret
                    let mut y = -anchor.offset;
                    if cix >= ix {
                        for j in ix..cix {
                            y += sh.height(&blocks[j], width, t);
                        }
                    } else {
                        for j in cix..ix {
                            y -= sh.height(&blocks[j], width, t);
                        }
                    }
                    let caret_top = y + row_y;
                    if caret_top < px(0.) {
                        anchor.offset += caret_top;
                    } else if caret_top + lh > bounds.size.height {
                        anchor.offset += caret_top + lh - bounds.size.height;
                    }
                }
            }
        }

        // Normalize the anchor so that 0 <= offset < height(anchor block), except above the first
        // block. Blocks crossed on the way are not shaped: cached heights or estimates (the real
        // editor keeps these in a sum tree, so a jump is O(log n), not a walk).
        let normalize = |sh: &super::Shared, ix: &mut usize, anchor: &mut ScrollAnchor| {
            loop {
                if anchor.offset < px(0.) && *ix > 0 {
                    *ix -= 1;
                    anchor.offset += sh.height(&blocks[*ix], width, t);
                    continue;
                }
                let h = sh.height(&blocks[*ix], width, t);
                if anchor.offset >= h && *ix + 1 < n {
                    anchor.offset -= h;
                    *ix += 1;
                    continue;
                }
                break;
            }
            if *ix == 0 {
                anchor.offset = anchor.offset.max(px(-TOP * z));
            }
        };
        normalize(&sh, &mut ix, &mut anchor);
        // Bottom clamp: the end of the document stops at mid-viewport (Word stops similarly).
        let floor = bounds.size.height * 0.5;
        let mut below = -anchor.offset;
        let mut j = ix;
        while j < n && below < floor {
            below += sh.height(&blocks[j], width, t);
            j += 1;
        }
        if j == n && below < floor && !(ix == 0 && anchor.offset <= px(-TOP * z)) {
            anchor.offset -= floor - below;
            normalize(&sh, &mut ix, &mut anchor);
        }
        anchor.block = blocks[ix].id;
        sh.scroll = Some(anchor);

        // Lay out only what is visible (plus one block of overscan each side).
        let mut visible = Vec::new();
        let mut y = bounds.origin.y - anchor.offset;
        if ix > 0 {
            let l = sh.layout(&blocks[ix - 1], width, t, &view.palette, window);
            visible.push(Placed { id: blocks[ix - 1].id, ix: ix - 1, origin: point(column_x, y - l.height), layout: l });
        }
        let mut j = ix;
        while j < n && y < bounds.bottom() + px(200.) {
            let l = sh.layout(&blocks[j], width, t, &view.palette, window);
            let h = l.height;
            visible.push(Placed { id: blocks[j].id, ix: j, origin: point(column_x, y), layout: l });
            y += h;
            j += 1;
        }
        sh.visible = visible;
        // Drop cache entries for blocks that no longer exist.
        if sh.cache.len() > n * 2 {
            let live: std::collections::HashSet<_> = blocks.iter().map(|b| b.id).collect();
            sh.cache.retain(|id, _| live.contains(id));
        }
        drop(sh);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        Prepaint { hitbox, column_x }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        pre: &mut Prepaint,
        window: &mut Window,
        cx: &mut App,
    ) {
        let entity = self.view.clone();
        let focus = self.view.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
        window.set_cursor_style(CursorStyle::IBeam, &pre.hitbox);
        let _ = pre.column_x;

        let view = self.view.read(cx);
        let shared = view.shared.clone();
        let p = view.palette.clone();
        let t = view.typography.clone();
        let selected = view.editor.selected_ranges();
        let highlights = view.highlights.clone();
        let collapsed = view.editor.selection().is_collapsed();
        let head = view.editor.selection().head;
        let affinity = view.affinity;
        let focused = focus.is_focused(window);
        let visible: Vec<Placed> = shared.borrow().visible.clone();
        // Copy what paint needs (visible blocks only) so `cx` is free for text painting.
        let doc = &view.editor.doc;
        let vis: Vec<(cb_richtext::Block, Option<u64>)> =
            visible.iter().map(|v| (doc.blocks[v.ix].clone(), doc.display_number(v.ix))).collect();

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for (v, (b, number)) in visible.iter().zip(&vis) {
                let l = &v.layout;
                let text_origin = v.origin + l.text_origin;
                let lh = l.m.line_height;

                // Quote bars: one per quote container, spanning the whole block so they join up.
                let mut x = v.origin.x;
                for c in &b.path {
                    match c {
                        Container::Quote { .. } => {
                            let bar = Bounds::new(point(x + px(2.), v.origin.y), size(px(3. * t.zoom), l.height));
                            window.paint_quad(fill(bar, p.quote_bar));
                            x += px(QUOTE_INDENT * t.zoom);
                        }
                        Container::Item(_) => x += px(ITEM_INDENT * t.zoom),
                    }
                }

                // Code background.
                if matches!(b.kind, cb_richtext::BlockKind::Code { .. }) {
                    let bg = Bounds::new(point(text_origin.x - px(8.), text_origin.y - px(4.)), size(l.width - l.m.indent + px(16.), l.text_height + px(8.)));
                    window.paint_quad(fill(bg, p.code_bg));
                }

                // Horizontal rule.
                if b.kind == cb_richtext::BlockKind::Rule {
                    let r = Bounds::new(point(text_origin.x, text_origin.y + lh / 2.), size(l.width - l.m.indent, px(1.)));
                    window.paint_quad(fill(r, p.rule));
                }

                // List marker for the first leaf of an item.
                if let Some(item) = b.list_item().filter(|i| i.first) {
                    let mx = text_origin.x - px(ITEM_INDENT * t.zoom);
                    if let Some(checked) = item.checked {
                        let s = (l.m.font_size * 0.8).round();
                        let bx = Bounds::new(point(mx + px(2.), text_origin.y + (lh - s) / 2.), size(s, s));
                        window.paint_quad(gpui_kit::outline(bx, p.muted, BorderStyle::Solid));
                        if checked {
                            window.paint_quad(fill(bx.inset(px(3.)), p.text));
                        }
                    } else {
                        let label: SharedString = match item.kind {
                            ListKind::Bullet(_) => match b.list_depth() {
                                1 => "\u{2022}".into(),
                                2 => "\u{25E6}".into(),
                                _ => "\u{25AA}".into(),
                            },
                            ListKind::Ordered(d) => format!("{}{}", number.unwrap_or(1), d as char).into(),
                        };
                        let run = TextRun {
                            len: label.len(),
                            font: font(t.body.clone()),
                            color: p.text,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(label, l.m.font_size, &[run], None);
                        let _ = line.paint(point(mx, text_origin.y), lh, TextAlign::Left, None, window, cx);
                    }
                }

                // Find matches (under the selection).
                for (_, r) in highlights.iter().filter(|(id, _)| *id == b.id) {
                    for (ri, row) in l.rows.iter().enumerate() {
                        let (s, e) = (r.start.max(row.start), r.end.min(row.end));
                        if s >= e {
                            continue;
                        }
                        let (x0, x1) = (l.x_for(ri, s), l.x_for(ri, e));
                        let rect = Bounds::new(point(text_origin.x + x0, text_origin.y + row.y), size(x1 - x0, lh));
                        window.paint_quad(fill(rect, p.search));
                    }
                }

                // Selection highlight.
                if let Some((_, r)) = selected.iter().find(|(id, _)| *id == b.id).filter(|_| !collapsed) {
                    let continues = selected.last().is_some_and(|(id, _)| *id != b.id);
                    for (ri, row) in l.rows.iter().enumerate() {
                        let s = r.start.max(row.start);
                        let e = r.end.min(row.end);
                        let tail = (continues && ri + 1 == l.rows.len()) || (r.end > row.end && row.last_in_line);
                        if s > e || (s == e && !tail) {
                            continue;
                        }
                        let x0 = l.x_for(ri, s);
                        let mut x1 = l.x_for(ri, e);
                        if tail {
                            x1 += l.m.font_size * 0.35;
                        }
                        let rect = Bounds::new(point(text_origin.x + x0, text_origin.y + row.y), size(x1 - x0, lh));
                        window.paint_quad(fill(rect, p.selection));
                    }
                }

                // Text: inline-code backgrounds, then glyphs, for rows inside the viewport only.
                // gpui-wrapped pieces paint whole; long lines paint row by row, each row shaped
                // with `shape_line` (a cache hit while the row's text and runs are unchanged).
                let mut row0 = 0;
                for (li, piece) in l.pieces.iter().enumerate() {
                    let n = l.rows[row0..].iter().take_while(|r| r.line == li).count();
                    let first = row0;
                    row0 += n;
                    let y0 = text_origin.y + l.rows[first].y;
                    if y0 + lh * n < bounds.top() || y0 > bounds.bottom() {
                        continue;
                    }
                    match piece {
                        Piece::Wrapped(wl) => {
                            let o = point(text_origin.x, y0);
                            let _ = wl.paint_background(o, lh, TextAlign::Left, None, window, cx);
                            let _ = wl.paint(o, lh, TextAlign::Left, None, window, cx);
                        }
                        Piece::Long(_) => {
                            for r in &l.rows[first..first + n] {
                                let y = text_origin.y + r.y;
                                if y + lh < bounds.top() || y > bounds.bottom() {
                                    continue;
                                }
                                let row_text: SharedString = l.text[r.start..r.end].to_string().into();
                                let line = window.text_system().shape_line(row_text, l.m.font_size, &slice_runs(&l.runs, r.start..r.end), None);
                                let o = point(text_origin.x, y);
                                let _ = line.paint_background(o, lh, TextAlign::Left, None, window, cx);
                                let _ = line.paint(o, lh, TextAlign::Left, None, window, cx);
                            }
                        }
                    }
                }

                // A Rule or Raw block with the caret on it is selected as a whole (it is atomic).
                if collapsed && b.id == head.block && b.kind.is_atomic() {
                    let r = Bounds::new(point(text_origin.x - px(4.), v.origin.y + px(2.)), size(l.width - l.m.indent + px(8.), l.height - px(4.)));
                    window.paint_quad(fill(r, p.selection));
                    continue;
                }

                // Caret.
                if focused && b.id == head.block {
                    let c = l.position(head.offset, affinity);
                    let caret = Bounds::new(point(text_origin.x + c.x, text_origin.y + c.y), size(px(2.), lh));
                    window.paint_quad(fill(caret, p.caret));
                }
            }
        });

        // Mouse: hit-test against this frame's geometry (shared.visible).
        let hitbox = pre.hitbox.clone();
        {
            let (entity, shared, hitbox) = (entity.clone(), shared.clone(), hitbox.clone());
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || e.button != MouseButton::Left || !hitbox.is_hovered(window) {
                    return;
                }
                let Some(hit) = shared.borrow().hit_test(e.position) else { return };
                let pos = e.position;
                entity.update(cx, |v, cx| {
                    if !v.click_checkbox(pos, window, cx) {
                        v.mouse_down(hit, e.modifiers.shift, e.click_count, window, cx)
                    }
                });
            });
        }
        {
            let (entity, shared) = (entity.clone(), shared.clone());
            window.on_mouse_event(move |e: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || e.pressed_button != Some(MouseButton::Left) {
                    return;
                }
                let Some(hit) = shared.borrow().hit_test(e.position) else { return };
                entity.update(cx, |v, cx| v.mouse_drag(hit, window, cx));
            });
        }
        {
            let entity = entity.clone();
            window.on_mouse_event(move |_: &MouseUpEvent, phase, _window, cx| {
                if phase == DispatchPhase::Bubble {
                    entity.update(cx, |v, _| v.selecting = false);
                }
            });
        }
        {
            let entity = entity.clone();
            window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || !hitbox.is_hovered(window) {
                    return;
                }
                let lh = px(25.5);
                let dy = e.delta.pixel_delta(lh).y;
                entity.update(cx, |v, cx| v.scroll_by(-dy, cx));
                // The IME candidate window follows the caret.
                window.invalidate_character_coordinates();
            });
        }
        let _ = Rc::strong_count(&shared);
    }
}
