//! The times in the right margin: where a video was when a paragraph was begun. A click goes back to that place in the
//! video and plays it, also when the video was closed meanwhile.

use cb_richtext::{BlockId, VideoTime};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px, scale};
use cb_ui_richtext::{RichTextView, Thing, beside_text};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    AnyElement, App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Role, SharedString,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, div,
};

use crate::video;

/// From a time to the edge of the page, where the scroll bar is.
pub const EDGE: f32 = 16.;
/// From the text to a time, at least.
const LEAST_GAP: f32 = 8.;
/// On a very wide page they stand no further from the text than this: one looks for the paragraph from there. It is where
/// they stand beside remarks, so they stay there when the first remark is made.
const FURTHEST: f32 = super::margin::GAP + super::margin::WIDEST;
/// Room for "59:59", and for "1:59:59".
const SHORT: f32 = 38.;
const LONG: f32 = 50.;
const SIZE: f32 = 12.;
/// How high one is, which is less than a line of the text.
const TALL: f32 = 22.;
/// From the edge of the sheet to the find bar on it.
const BAR: f32 = 16.;

pub struct Times {
    editor: Entity<RichTextView>,
    of: Vec<(BlockId, Vec<VideoTime>)>,
    pub width: f32,
    /// How much of the page is beside the sheet with the text on it, at each side.
    outside: f32,
}

/// Something else that stands in the same lane, beside its place in the text.
pub type Other = (BlockId, usize, AnyElement);

impl Times {
    /// The times of a text. None if it has none.
    pub fn of(editor: &Entity<RichTextView>, cx: &App) -> Option<Times> {
        let blocks = &editor.read(cx).editor.doc.blocks;
        let of: Vec<_> = blocks.iter().filter(|b| !b.times.is_empty()).map(|b| (b.id, b.times.clone())).collect();
        let width = of.iter().flat_map(|(_, times)| times).map(width_of).fold(0., f32::max);
        (!of.is_empty()).then(|| Times { editor: editor.clone(), of, width, outside: 0. })
    }

    /// Where they stand, from the right edge of a page with `free` beside the text and `taken` of that by other things.
    pub fn right(&self, free: f32, taken: Option<f32>) -> f32 {
        (free - taken.unwrap_or(FURTHEST) - LEAST_GAP - self.width).max(EDGE)
    }

    /// What is drawn over the page, on its right. `free` and `taken` as in [`Times::right`].
    pub fn lane(self, free: f32, taken: Option<f32>, top: f32, others: Vec<Other>, cx: &App) -> AnyElement {
        let right = self.right(free, taken);
        let Times { editor, of, width, outside } = self;
        let v = editor.read(cx);
        // The find bar lies over the text, and this would lie over the bar.
        let top = if right + width > outside + BAR { top + v.under_bar() } else { top };
        let tall = TALL * (v.typography.zoom / scale()).min(1.);
        let keep = v.locked();
        // While YouTube's player shows, a tooltip would come up under it.
        let named = !crate::webview::is_in_sight(cx);
        let times = of.into_iter().map(|(block, times)| {
            let editor = editor.downgrade();
            let make = move || {
                let rows = times.into_iter().enumerate().map(|(n, time)| {
                    let row = div().h(px(tall)).flex().items_center();
                    row.child(one(editor.clone(), block, n, time, tall, keep, named))
                });
                div().w_full().flex().flex_col().items_end().children(rows).into_any_element()
            };
            (block, 0, Thing::Made(Box::new(make)))
        });
        let others = others.into_iter().map(|(block, at, el)| {
            (block, at, Thing::There(div().w_full().flex().justify_end().child(el).into_any_element()))
        });
        let things = beside_text(&editor, times.chain(others).collect()).close(px(tall));
        div().absolute().top(px(top)).bottom_0().right(px(right)).w(px(width)).child(things).into_any_element()
    }
}

fn one(
    text: WeakEntity<RichTextView>,
    block: BlockId,
    n: usize,
    time: VideoTime,
    tall: f32,
    keep: bool,
    named: bool,
) -> AnyElement {
    let says = SharedString::from(time.says());
    let to = time.clone();
    let label = shell::pressable(div().id(SharedString::from(format!("time-{block:?}-{n}"))), Role::Link, says.clone())
        .px(px(3.))
        .rounded(px(4.))
        .whitespace_nowrap()
        .text_size(px(SIZE.min(tall * 0.6)))
        .line_height(px(tall - 4.))
        .text_color(c(colors::TEXT_MUTED))
        .hover(|s| s.text_color(c(colors::ACCENT)).underline())
        // The text lies under it: a click on a time does not move the caret, nor take the keyboard.
        .block_mouse_except_scroll()
        .capture_any_mouse_down(|_, window, _| window.prevent_default())
        .child(time.label())
        .debug_selector(|| format!("time {}", time.label()))
        .on_click(move |_, window, cx| video::watch(&to, window, cx));
    let label = if named { label.tooltip(move |window, cx| Tooltip::new(says.clone()).build(window, cx)) } else { label };
    if keep {
        return label.into_any_element();
    }
    label
        .context_menu(move |menu, _, _| {
            let (text, time) = (text.clone(), time.clone());
            menu.item(PopupMenuItem::new("Remove this time").on_click(move |_, window, cx| {
                text.update(cx, |v, cx| v.remove_time(block, &time, window, cx)).ok();
            }))
        })
        .into_any_element()
}

fn width_of(time: &VideoTime) -> f32 {
    if time.secs >= 3600 { LONG } else { SHORT }
}

/// How wide the sheet with the text may be on a page `page` wide that keeps `around` free at its sides, and how much of the
/// page is free beside the lines then. There is room for the times the text has, and for those it is going to have while
/// somebody watches a video.
pub fn room(editor: &Entity<RichTextView>, times: Option<&mut Times>, page: f32, around: f32, cx: &mut App) -> (f32, f32) {
    let coming = video::watched_now(cx).filter(|_| !editor.read(cx).read_only).map_or(0., |t| width_of(&t));
    let widest = times.as_ref().map_or(0., |t| t.width).max(coming);
    let need = if widest > 0. && !cb_ui_kit::page_alone(cx) { EDGE + widest + LEAST_GAP } else { 0. };
    editor.update(cx, |v, _| {
        let width = v.page_width();
        let sheet = (page - 2. * around).min(width);
        let outside = (page - sheet) / 2.;
        v.least_margin = (need - outside).max(0.);
        if let Some(times) = times {
            times.outside = outside;
        }
        (width, outside + v.room_beside(sheet))
    })
}
