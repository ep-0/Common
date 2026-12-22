//! The list of the Common Book: every note there is, read a page at a time as the end comes near, with only the rows in
//! sight drawn. The arrow keys walk through it.

use std::collections::{HashMap, HashSet};

use cb_types::{EntryId, EntrySummary, Timestamp};
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::{
    AnyElement, App, Context, FocusHandle, FontWeight, IntoElement, ListAlignment, ListOffset, ListState, ParentElement as _,
    Styled as _, Window, div,
};

use super::BookScreen;
use crate::date_group;

/// Notes read at once.
const PAGE: u32 = 100;
/// The next ones are read when this many rows or fewer are left.
const NEAR: usize = 30;
/// A page begins with the last rows there are. When notes came or went, it still fits on, or it is seen that it does not.
const OVERLAP: usize = 10;
/// The height of a row without the heading of its group, for the rows that were never drawn.
const ROW: f32 = 44.;

/// What is drawn: a row for each note, with the place the keyboard is at.
pub(super) struct Rows {
    pub(super) state: ListState,
    rows: Vec<(EntryId, FocusHandle)>,
    /// The ones that were pinned when the rows were put in this order.
    pinned: HashSet<EntryId>,
}

fn pinned_among(entries: &[EntrySummary]) -> HashSet<EntryId> {
    entries.iter().filter(|e| e.pinned).map(|e| e.id).collect()
}

impl Rows {
    pub(super) fn new() -> Self {
        Rows {
            state: ListState::new(0, ListAlignment::Top, gpui_kit::px(400.)),
            rows: Vec::new(),
            pinned: HashSet::new(),
        }
    }

    /// Other notes are going to be shown, from the top.
    fn start_over(&mut self) {
        self.rows.clear();
        self.pinned.clear();
        self.state.reset(0);
    }

    /// The notes were read again. A pin that moved none of them is no reason to pass over its row later.
    fn read_again(&mut self, entries: &[EntrySummary]) {
        if self.rows.len() == entries.len() && self.rows.iter().zip(entries).all(|((id, _), e)| *id == e.id) {
            self.pinned = pinned_among(entries);
        }
    }

    /// Follows a change of the notes. The row at the top stays where it is, and so does the keyboard.
    fn follow(&mut self, entries: &[EntrySummary], cx: &App) {
        let same = |(row, e): &(&(EntryId, FocusHandle), &EntrySummary)| row.0 == e.id;
        let head = self.rows.iter().zip(entries).take_while(same).count();
        if head == self.rows.len() && head == entries.len() {
            // A pin may have changed already, and the order that follows from it is still to be read.
            return;
        }
        let was_pinned = std::mem::replace(&mut self.pinned, pinned_among(entries));
        let left = self.rows.len().min(entries.len()) - head;
        let tail = self.rows.iter().rev().zip(entries.iter().rev()).take(left).take_while(same).count();
        let (old, new) = (head..self.rows.len() - tail, head..entries.len() - tail);

        let top = self.state.logical_scroll_top();
        let at_the_top = top.item_ix == 0 && top.offset_in_item == gpui_kit::px(0.);
        let below: Vec<EntryId> = self.rows.iter().skip(top.item_ix).map(|(id, _)| *id).collect();

        let mut had: HashMap<EntryId, FocusHandle> = self.rows.splice(old.clone(), []).collect();
        let added = entries[new.clone()].iter().map(|e| (e.id, had.remove(&e.id).unwrap_or_else(|| cx.focus_handle())));
        let added: Vec<_> = added.collect();
        self.state.splice_focusable(old, added.iter().map(|(_, focus)| Some(focus.clone())));
        self.rows.splice(head..head, added);
        if new.end < entries.len() {
            // The heading of a group may have gone to it or from it.
            self.state.remeasure_items(new.end..new.end + 1);
        }
        self.state = self.state.clone().with_uniform_item_height(px(ROW));

        if at_the_top {
            return self.state.scroll_to(ListOffset { item_ix: 0, offset_in_item: gpui_kit::px(0.) });
        }
        // The same row, or the first one after it that is still there. One that was pinned or unpinned went to another
        // place, and the list does not go there with it.
        let stayed = |id: &EntryId| was_pinned.contains(id) == self.pinned.contains(id);
        let mut below = below.iter().enumerate().filter(|&(_, id)| stayed(id));
        let now: HashMap<EntryId, usize> = self.rows.iter().enumerate().map(|(ix, (id, _))| (*id, ix)).collect();
        if let Some((gone, ix)) = below.find_map(|(gone, id)| Some((gone, *now.get(id)?))) {
            let offset_in_item = if gone == 0 { top.offset_in_item } else { gpui_kit::px(0.) };
            self.state.scroll_to(ListOffset { item_ix: ix, offset_in_item });
        }
    }

    fn focused(&self, window: &Window) -> Option<usize> {
        self.rows.iter().position(|(_, focus)| focus.is_focused(window))
    }

    pub(super) fn position(&self, handle: &FocusHandle) -> Option<usize> {
        self.rows.iter().position(|(_, focus)| focus == handle)
    }
}

impl BookScreen {
    /// Other notes are wanted (another view, a search): they are shown from the top.
    pub(super) fn start_over(&mut self, cx: &mut Context<Self>) {
        self.fresh = true;
        self.reload(cx);
    }

    /// Reads the notes again, as many as are shown: some came, went or changed.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let mut query = self.query(cx);
        let shown = u32::try_from(self.entries.len()).unwrap_or(u32::MAX);
        // One more, for the one that may have come.
        query.limit = if self.fresh { PAGE } else { PAGE.max(shown.saturating_add(1)) };
        let pending = cb_ui_kit::core(cx).query_entries(query);
        self._more = None;
        self.loading_more = false;
        self._load = Some(cx.spawn(async move |this, cx| {
            let Ok(page) = pending.await else { return };
            this.update(cx, |s, cx| {
                let fresh = std::mem::take(&mut s.fresh);
                if fresh {
                    s.rows.start_over();
                }
                // Pins count only where they put the notes in order.
                let pinned_first = s.pinned_first(cx);
                let place = |e: &EntrySummary| (pinned_first && e.pinned, e.created_at);
                let was = s.selected.and_then(|id| s.entries.iter().find(|e| e.id == id)).map(place);
                s.entries = page.items;
                s.total = page.total;
                s.rows.read_again(&s.entries);
                // Older than the last one shown: it was pushed down, and is not gone.
                let last = s.entries.last().map(place);
                let further_down = !fresh && s.more_to_read() && was.zip(last).is_some_and(|(was, last)| was <= last);
                if s.selected.is_some_and(|id| s.is_listed(id)) {
                    s.unlisted = false;
                } else if further_down {
                    s.unlisted = true;
                } else if !s.unlisted {
                    s.selected = None;
                    s.detail = None;
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn query(&self, cx: &App) -> cb_types::EntryQuery {
        self.view.query(self.filter.read(cx).value().to_string())
    }

    /// Whether the pinned notes stand before the others in what is shown.
    fn pinned_first(&self, cx: &App) -> bool {
        self.view.shows_pinned_first(!self.filter.read(cx).value().trim().is_empty())
    }

    fn more_to_read(&self) -> bool {
        (self.entries.len() as u64) < self.total
    }

    /// Reads the next notes.
    pub(super) fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.loading_more || self.fresh || !self.more_to_read() {
            return;
        }
        self.loading_more = true;
        let mut query = self.query(cx);
        query.offset = u32::try_from(self.entries.len().saturating_sub(OVERLAP)).unwrap_or(u32::MAX);
        query.limit = PAGE + OVERLAP as u32;
        let pending = cb_ui_kit::core(cx).query_entries(query);
        self._more = Some(cx.spawn(async move |this, cx| {
            let page = pending.await;
            this.update(cx, |s, cx| {
                s.loading_more = false;
                let Ok(page) = page else { return };
                let last = s.entries.last().map(|e| e.id);
                if !page.items.iter().any(|e| Some(e.id) == last) {
                    // Too much changed meanwhile for it to fit on.
                    return s.reload(cx);
                }
                s.total = page.total;
                let there: HashSet<EntryId> = s.entries.iter().map(|e| e.id).collect();
                let next = page.items.into_iter().skip_while(|e| Some(e.id) != last);
                let next: Vec<EntrySummary> = next.filter(|e| !there.contains(&e.id)).collect();
                if next.is_empty() {
                    // Nothing follows, whatever was counted.
                    s.total = s.entries.len() as u64;
                }
                s.entries.extend(next);
                cx.notify();
            })
            .ok();
        }));
    }

    /// Brings the rows in step with the notes before they are drawn.
    pub(super) fn follow_rows(&mut self, cx: &App) {
        self.rows.follow(&self.entries, cx);
    }

    /// The note whose row is at the top of the list, as far as that is scrolled.
    pub fn top_note(&self) -> Option<EntryId> {
        self.rows.rows.get(self.rows.state.logical_scroll_top().item_ix).map(|(id, _)| *id)
    }

    /// The row Tab goes to: the one the keyboard was on, the open note or the first in sight. The arrows do the rest.
    pub(super) fn tab_row(&self, window: &Window) -> usize {
        let top = self.rows.state.logical_scroll_top().item_ix;
        let in_sight = |ix: &usize| self.rows.state.bounds_for_item(*ix).is_some();
        let open = || self.entries.iter().position(|e| Some(e.id) == self.selected).filter(in_sight);
        self.rows.focused(window).or_else(open).unwrap_or(top)
    }

    /// One row, under the heading of its group if it is the first of it.
    pub(super) fn render_item(
        &mut self,
        ix: usize,
        tab_row: usize,
        now: Timestamp,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if ix + NEAR >= self.entries.len() {
            self.load_more(cx);
        }
        let Some((e, (_, focus))) = self.entries.get(ix).zip(self.rows.rows.get(ix)) else {
            return div().into_any_element();
        };
        let pinned_first = self.pinned_first(cx);
        let group_of = |row: &EntrySummary| {
            if pinned_first && row.pinned {
                "Pinned"
            } else {
                date_group(row.created_at, now)
            }
        };
        let group = group_of(e);
        let first = ix == 0 || group_of(&self.entries[ix - 1]) != group;
        let focus = focus.clone().tab_index(0).tab_stop(ix == tab_row);
        let row = self.render_row(ix, e, &focus, now, narrow, cx).into_any_element();
        div()
            .w_full()
            .children(first.then(|| {
                div()
                    .px(px(20.))
                    .pt(px(18.))
                    .pb(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c(colors::TEXT_MUTED))
                    .child(group)
            }))
            .child(row)
            .into_any_element()
    }

    /// The keyboard is on the list: on a row, or on the page itself, where a click leaves it.
    pub(super) fn on_the_list(&self, window: &Window) -> bool {
        self.focus.is_focused(window) || self.rows.focused(window).is_some()
    }

    /// The note of the row the keyboard is on.
    pub(super) fn note_in_hand(&self, window: &Window) -> Option<EntryId> {
        self.rows.focused(window).and_then(|ix| self.entries.get(ix)).map(|e| e.id)
    }

    /// The arrows, Home, End, and the page keys. `false` for any other key.
    pub(super) fn walk(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(last) = self.entries.len().checked_sub(1) else { return false };
        let open = || self.entries.iter().position(|e| Some(e.id) == self.selected);
        let at = self.rows.focused(window).or_else(open);
        let top = self.rows.state.logical_scroll_top().item_ix;
        let screen = ((self.rows.state.viewport_bounds().size.height / px(ROW)) as usize).max(2) - 1;
        let to = match key {
            "down" => at.map_or(top, |ix| ix + 1),
            "up" => at.map_or(top, |ix| ix.saturating_sub(1)),
            "pagedown" => at.unwrap_or(top) + screen,
            "pageup" => at.unwrap_or(top).saturating_sub(screen),
            "home" => 0,
            "end" => last,
            _ => return false,
        };
        self.go_to_row(to.min(last), window, cx);
        true
    }

    /// Puts the keyboard on a row. An open panel shows the note of that row.
    pub(super) fn go_to_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.follow_rows(cx);
        let (Some((id, focus)), state) = (self.rows.rows.get(ix), &self.rows.state) else { return };
        let id = *id;
        focus.focus(window, cx);
        state.scroll_to_reveal_item(ix);
        // While notes are picked the keyboard goes from one to the next and opens none.
        if self.picked.is_empty() && self.selected.is_some_and(|open| open != id) {
            self.select(id, cx);
        }
        cx.notify();
    }
}
