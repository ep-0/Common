//! The document element: virtualized layout of visible blocks (anchor-based scrolling), then
//! paint of selection, text, list markers, quote bars, rules, code backgrounds and the caret.

use std::rc::Rc;

use gpui_kit::{
    App, BorderStyle, Bounds, ContentMask, CursorStyle, DispatchPhase, Element, ElementId, ElementInputHandler, Entity,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, LayoutId, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, SharedString, Style, TextAlign, TextRun, UnderlineStyle, Window, fill, font,
    point, px, relative, size,
};

use super::layout::{ITEM_INDENT, Piece, QUOTE_INDENT, slice_runs};
use super::{Placed, RichTextEvent, RichTextView, ScrollAnchor};
use cb_richtext::{Container, ListKind};

/// Horizontal page margin around the text column (unzoomed).
pub(crate) const MARGIN: f32 = 48.0;
/// The margin of a page that is so narrow that the text needs the room.
const SMALL_MARGIN: f32 = 24.0;
/// Top padding above the first block.
const TOP: f32 = 32.0;

/// The margin at both sides of the text on a page of this width. It gives way slowly, so that nothing jumps while the
/// page is made narrower.
pub(crate) fn margin(width: f32) -> f32 {
    ((width - 260.) * 0.16).clamp(SMALL_MARGIN, MARGIN)
}

pub struct DocElement {
    pub view: Entity<RichTextView>,
}

pub struct Prepaint {
    hitbox: Hitbox,
    /// The numbers of footnotes, which can be clicked.
    notes: Vec<Hitbox>,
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
        let scale = view.app_scale();
        let margin = view.margin(f32::from(bounds.size.width) / scale) * scale;
        let width = (bounds.size.width - px(2. * margin)).min(px(t.measure * z)).max(px(120.));
        let column_x = bounds.origin.x + ((bounds.size.width - width) / 2.).max(px(0.));
        let mut sh = view.shared.borrow_mut();
        sh.bounds = Some(bounds);
        sh.column_width = Some(width);

        let n = blocks.len();
        let ix_of = |id| blocks.iter().position(|b| b.id == id);
        let mut anchor = sh.scroll.unwrap_or(ScrollAnchor { block: blocks[0].id, offset: px(-TOP * z) });
        let mut ix = ix_of(anchor.block).unwrap_or(0);
        if let Some(down) = sh.reach.asked.take() {
            let offset = if sh.reach.is_end(down) {
                // With the heights these paragraphs really have: the last line is to be where it always is there.
                ix = n;
                let mut above = bounds.size.height * 0.5;
                while ix > 0 && above > px(0.) {
                    ix -= 1;
                    if !sh.hides(blocks[ix].id) {
                        above -= sh.layout(&blocks[ix], width, t, &view.palette, window).height;
                    }
                }
                -above
            } else {
                let found = sh.reach.find(down - px(TOP * z));
                ix = found.0.min(n - 1);
                found.1
            };
            anchor = ScrollAnchor { block: blocks[ix].id, offset };
            sh.reach.moved = true;
        }

        // Autoscroll: keep the caret row inside the viewport, or in the middle of it.
        let centre = std::mem::take(&mut sh.centre);
        if std::mem::take(&mut sh.autoscroll) {
            let head = view.editor.selection().head;
            if let Some(cix) = ix_of(head.block) {
                let cl = sh.layout(&blocks[cix], width, t, &view.palette, window);
                let row_y = cl.text_origin.y + cl.position(head.offset, view.affinity).y;
                let lh = cl.m.line_height;
                let near = sh.visible.first().map_or(0, |v| v.ix).saturating_sub(1)..=sh.visible.last().map_or(0, |v| v.ix) + 1;
                if !near.contains(&cix) && sh.only.is_none() {
                    // Far jump (Ctrl+End, find): put the caret a third of the way down.
                    let down = if centre { (bounds.size.height - lh) / 2. } else { bounds.size.height / 3. };
                    anchor = ScrollAnchor { block: head.block, offset: row_y - down };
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
                    if centre {
                        anchor.offset += caret_top - (bounds.size.height - lh) / 2.;
                    } else if caret_top < px(0.) {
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
        let dim_others = view.dim_inactive && !view.read_only && !view.set_aside && sh.only.is_none();
        let active_blocks = dim_others.then(|| {
            let sel = view.editor.selection();
            let a = ix_of(sel.anchor.block).unwrap_or(0);
            let h = ix_of(sel.head.block).unwrap_or(a);
            a.min(h)..=a.max(h)
        });
        let is_dimmed = |bix: usize| active_blocks.as_ref().is_some_and(|r| !r.contains(&bix));
        let mut visible = Vec::new();
        let mut y = bounds.origin.y - anchor.offset;
        if ix > 0 && !sh.hides(blocks[ix - 1].id) {
            let l = sh.layout_dimmed(&blocks[ix - 1], width, t, &view.palette, is_dimmed(ix - 1), window);
            visible.push(Placed { id: blocks[ix - 1].id, ix: ix - 1, origin: point(column_x, y - l.height), layout: l });
        }
        let mut j = ix;
        while j < n && y < bounds.bottom() + px(200.) {
            if sh.hides(blocks[j].id) {
                j += 1;
                continue;
            }
            let l = sh.layout_dimmed(&blocks[j], width, t, &view.palette, is_dimmed(j), window);
            let h = l.height;
            visible.push(Placed { id: blocks[j].id, ix: j, origin: point(column_x, y), layout: l });
            y += h;
            j += 1;
        }
        sh.visible = visible;
        // With the heights that were found just now.
        let heights: Vec<Pixels> = blocks.iter().map(|b| sh.height(b, width, t)).collect();
        sh.reach.drawn(heights, ix, anchor.offset, px(TOP * z), bounds.size);
        // Drop cache entries for blocks that no longer exist.
        if sh.cache.len() > n * 2 {
            let live: std::collections::HashSet<_> = blocks.iter().map(|b| b.id).collect();
            sh.cache.retain(|id, _| live.contains(id));
        }
        drop(sh);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let on_screen = view.note_targets().into_iter().map(|(rect, _)| rect.intersect(&bounds)).filter(|r| !r.is_empty());
        let notes = on_screen.map(|r| window.insert_hitbox(r, HitboxBehavior::Normal)).collect();
        Prepaint { hitbox, notes, column_x }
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
        let follows = self.view.read(cx).followed().is_some();
        window.set_cursor_style(if follows { CursorStyle::PointingHand } else { CursorStyle::IBeam }, &pre.hitbox);
        for note in &pre.notes {
            window.set_cursor_style(CursorStyle::PointingHand, note);
        }
        let _ = pre.column_x;

        let view = self.view.read(cx);
        let shared = view.shared.clone();
        let p = view.palette.clone();
        let t = view.typography.clone();
        let selected = view.editor.selected_ranges();
        let highlights = view.highlights.clone();
        let underlined = view.underlined.clone();
        let collapsed = view.editor.selection().is_collapsed();
        let head = view.editor.selection().head;
        let affinity = view.affinity;
        let focused = focus.is_focused(window);
        let visible: Vec<Placed> = shared.borrow().visible.clone();
        // Copy what paint needs (visible blocks only) so `cx` is free for text painting.
        let doc = &view.editor.doc;
        let vis: Vec<(cb_richtext::Block, Option<u64>)> =
            visible.iter().map(|v| (doc.blocks[v.ix].clone(), doc.display_number(v.ix))).collect();
        let misspelled: Vec<_> = vis.iter().map(|(b, _)| view.misspelled(b)).collect();

        let dim_p = p.dimmed();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for ((v, (b, number)), misspelled) in visible.iter().zip(&vis).zip(&misspelled) {
                let l = &v.layout;
                let bp = if l.dimmed { &dim_p } else { &p };
                let text_origin = v.origin + l.text_origin;
                let lh = l.m.line_height;

                // Quote bars: one per quote container, spanning the whole block so they join up.
                let mut x = v.origin.x;
                for c in &b.path {
                    match c {
                        Container::Quote { .. } => {
                            let bar = Bounds::new(point(x + px(2.), v.origin.y), size(px(3. * t.zoom), l.height));
                            window.paint_quad(fill(bar, bp.quote_bar));
                            x += px(QUOTE_INDENT * t.zoom);
                        }
                        Container::Item(_) => x += px(ITEM_INDENT * t.zoom),
                    }
                }

                // Code background.
                if matches!(b.kind, cb_richtext::BlockKind::Code { .. }) {
                    let bg = Bounds::new(point(text_origin.x - px(8.), text_origin.y - px(4.)), size(l.width - l.m.indent + px(16.), l.text_height + px(8.)));
                    window.paint_quad(fill(bg, bp.code_bg));
                }

                // Horizontal rule.
                if b.kind == cb_richtext::BlockKind::Rule {
                    let r = Bounds::new(point(text_origin.x, text_origin.y + lh / 2.), size(l.width - l.m.indent, px(1.)));
                    window.paint_quad(fill(r, bp.rule));
                }

                // List marker for the first leaf of an item.
                if let Some(item) = b.list_item().filter(|i| i.first) {
                    let mx = text_origin.x - px(ITEM_INDENT * t.zoom);
                    if let Some(checked) = item.checked {
                        let s = (l.m.font_size * 0.8).round();
                        let bx = Bounds::new(point(mx + px(2.), text_origin.y + (lh - s) / 2.), size(s, s));
                        window.paint_quad(gpui_kit::outline(bx, bp.muted, BorderStyle::Solid));
                        if checked {
                            window.paint_quad(fill(bx.inset(px(3.)), bp.text));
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
                            color: bp.text,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(label, l.m.font_size, &[run], None);
                        let _ = line.paint(point(mx, text_origin.y), lh, TextAlign::Left, None, window, cx);
                    }
                }

                // Gaps, and find matches (under the selection).
                let gaps = b.gaps().into_iter().map(|r| (r, p.gap));
                let matches = highlights.iter().filter(|(id, _)| *id == b.id).map(|(_, r)| (r.clone(), p.search));
                for (r, color) in gaps.chain(matches) {
                    for (ri, row) in l.rows.iter().enumerate() {
                        let (s, e) = (r.start.max(row.start), r.end.min(row.end));
                        if s >= e {
                            continue;
                        }
                        let (x0, x1) = (l.x_for(ri, s), l.x_for(ri, e));
                        let rect = Bounds::new(point(text_origin.x + x0, text_origin.y + row.y), size(x1 - x0, lh));
                        window.paint_quad(fill(rect, color));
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

                shared.borrow().numbers.paint(v, b, &t, bp, window, cx);

                // Passages with a remark.
                for (_, r) in underlined.iter().filter(|(id, _)| *id == b.id) {
                    for (ri, row) in l.rows.iter().enumerate() {
                        let (s, e) = (r.start.max(row.start), r.end.min(row.end));
                        // Not the space where the line ends.
                        let e = s + l.text.get(s..e).map_or(0, |words| words.trim_end().len());
                        if s < e {
                            let (x0, x1) = (l.x_for(ri, s), l.x_for(ri, e));
                            let y = text_origin.y + row.y + lh / 2. + super::spelling::line_below(l.m.font_size) + px(2.);
                            window.paint_quad(fill(Bounds::new(point(text_origin.x + x0, y), size(x1 - x0, px(1.))), bp.remark));
                        }
                    }
                }

                // Misspelled words.
                for r in misspelled {
                    for (ri, row) in l.rows.iter().enumerate() {
                        let (s, e) = (r.start.max(row.start), r.end.min(row.end));
                        if s >= e {
                            continue;
                        }
                        let (x0, x1) = (l.x_for(ri, s), l.x_for(ri, e));
                        let y = text_origin.y + row.y + lh / 2. + super::spelling::line_below(l.m.font_size);
                        let line = UnderlineStyle { thickness: px(t.zoom.max(1.)), color: Some(bp.squiggle), wavy: true };
                        window.paint_underline(point(text_origin.x + x0, y), x1 - x0, &line);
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

        let moved = std::mem::take(&mut self.view.read(cx).shared.borrow_mut().reach.moved);
        entity.update(cx, |v, cx| {
            if moved {
                cx.emit(RichTextEvent::Scrolled);
            }
            v.check_spelling(cx);
        });

        // Mouse: hit-test against this frame's geometry (shared.visible).
        let hitbox = pre.hitbox.clone();
        {
            // Before the menu opens, which is about the word that was clicked.
            let (entity, hitbox) = (entity.clone(), hitbox.clone());
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || e.button != MouseButton::Right || !hitbox.is_hovered(window) {
                    return;
                }
                if !entity.update(cx, |v, cx| v.right_mouse_down(e.position, window, cx)) {
                    cx.stop_propagation();
                }
            });
        }
        {
            let (entity, shared, hitbox) = (entity.clone(), shared.clone(), hitbox.clone());
            window.on_mouse_event(move |e: &MouseDownEvent, phase, window, cx| {
                if phase != DispatchPhase::Bubble || e.button != MouseButton::Left || !hitbox.is_hovered(window) {
                    return;
                }
                let Some(hit) = shared.borrow().hit_test(e.position) else { return };
                let pos = e.position;
                entity.update(cx, |v, cx| {
                    if v.click_followed(pos, window, cx) {
                        return;
                    }
                    let plain = e.click_count == 1 && !e.modifiers.shift;
                    if !v.click_checkbox(pos, window, cx) && !(plain && v.click_note(pos, window, cx)) {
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
                if phase != DispatchPhase::Bubble || !hitbox.should_handle_scroll(window) {
                    return;
                }
                entity.update(cx, |v, cx| v.wheel(e, window, cx));
                cx.stop_propagation();
            });
        }
        let _ = Rc::strong_count(&shared);
    }
}
