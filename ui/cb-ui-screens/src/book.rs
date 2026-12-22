//! Common Book screen (studio-ui.md §4.2): views, search field, a calm note list grouped by date
//! (kind icon + one line + relative date) and, once a note is picked, its panel (headline, tags,
//! Insert in essay, Discuss, Related, Further reading; ⋯ → Version history…).

use std::collections::HashMap;
use std::rc::Rc;

use cb_types::{
    DeleteMode, EntryDetail, EntryId, EntryKind, EntryPatch, EntryQuery, EntrySummary, HeadlinePref, RefineStyle, ResourceId, Seed,
    Stage, StageSet, StageState, Timestamp, Visibility, WaitReason,
};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{PageCommand, Screen, ScreenView};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    AppContext as _, ClipboardItem, Context, Entity, FocusHandle, Focusable as _, FontWeight, InteractiveElement as _, IntoElement,
    MouseButton, ParentElement as _, Render, Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
};

use crate::essay::{last_essay, readings, start_and_open, unreachable_note, used_in};
use crate::history::NoteHistory;
use crate::insert::used_mark;
use crate::review::Review;
use crate::{GoThroughNew, NARROW, PairNotes, cut, from_lesson, kind_icon, kind_name, relative_date, set_status, with_workspace};

pub mod bears;
mod edit;
mod list;
mod pair;
mod together;

pub const CONTEXT: &str = "Book";

pub use edit::NoteForm;
pub(crate) use edit::{CONTEXT as FORM, offer_line, save_open_forms};

/// Shows a note on the Common Book page.
pub(crate) fn open_note(id: EntryId, window: &mut Window, cx: &mut gpui_kit::App) {
    with_workspace(window, cx, move |ws, window, cx| {
        ws.open(Screen::Book, window, cx);
        let book = ws.tabs.iter().find_map(|t| t.view.view.clone().downcast::<BookScreen>().ok());
        if let Some(book) = book {
            book.update(cx, |b, cx| {
                b.review = None;
                b.pairing = None;
                b.select(id, cx);
            });
        }
    });
}

/// How wide the panel of a note is.
const PANEL: f32 = 360.;
/// The room the list needs beside it. With less the note has the page to itself.
const BESIDE_PANEL: f32 = 340.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BookView {
    All,
    Inbox,
    Quotes,
    Thoughts,
    Questions,
    /// Readings kept for later, not notes (`reading`).
    ToRead,
    Archived,
}

impl BookView {
    pub const ALL: [BookView; 7] = [
        BookView::All,
        BookView::Inbox,
        BookView::Quotes,
        BookView::Thoughts,
        BookView::Questions,
        BookView::ToRead,
        BookView::Archived,
    ];
    fn label(self) -> &'static str {
        match self {
            BookView::All => "All notes",
            BookView::Inbox => "Inbox",
            BookView::Quotes => "Quotes",
            BookView::Thoughts => "Thoughts",
            BookView::Questions => "Questions",
            BookView::ToRead => "To read",
            BookView::Archived => "Archived",
        }
    }
    fn short(self) -> &'static str {
        match self {
            BookView::All => "All",
            other => other.label(),
        }
    }

    /// About how much room its tab takes, with the gap after it.
    fn tab_width(self) -> f32 {
        22. + 7. * self.short().len() as f32
    }

    /// The views that have a tab in a row of this width, and the rest, which is in a menu. The chosen one has a tab.
    fn that_fit(self, width: f32) -> (Vec<BookView>, Vec<BookView>) {
        let takes = |views: &[BookView]| views.iter().map(|v| v.tab_width()).sum::<f32>();
        let (mut shown, mut rest) = (Self::ALL.to_vec(), Vec::new());
        // The menu has a button.
        while shown.len() > 1 && takes(&shown) > if rest.is_empty() { width } else { width - 26. } {
            let last = if shown.last() == Some(&self) { shown.len() - 2 } else { shown.len() - 1 };
            rest.insert(0, shown.remove(last));
        }
        (shown, rest)
    }

    pub(crate) fn shows_pinned_first(self, searching: bool) -> bool {
        !searching && !matches!(self, BookView::Archived | BookView::ToRead)
    }

    pub fn query(self, text: String) -> EntryQuery {
        let searching = !text.trim().is_empty();
        let mut q = EntryQuery {
            text: searching.then_some(text),
            pinned_first: self.shows_pinned_first(searching),
            ..EntryQuery::default()
        };
        match self {
            BookView::All => {}
            BookView::Inbox => q.inbox = true,
            BookView::Quotes => q.kinds = vec![EntryKind::Quote, EntryKind::Excerpt],
            BookView::Thoughts => q.kinds = vec![EntryKind::Thought, EntryKind::Observation, EntryKind::Insight],
            BookView::Questions => q.kinds = vec![EntryKind::Question],
            // No notes: none was written in no time at all.
            BookView::ToRead => q.created = Some((Timestamp::UNIX_EPOCH, Timestamp::UNIX_EPOCH)),
            BookView::Archived => q.archived = Visibility::Only,
        }
        q
    }
}

pub struct BookScreen {
    pub view: BookView,
    filter: Entity<InputState>,
    /// The notes read so far; more are read as the end of the list comes near.
    pub entries: Vec<EntrySummary>,
    /// How many there are in this view.
    total: u64,
    rows: list::Rows,
    /// The view or the search changed and its notes are not here yet.
    fresh: bool,
    loading_more: bool,
    pub selected: Option<EntryId>,
    pub detail: Option<EntryDetail>,
    /// The chapter of the lessons that note was made from.
    pub made_from: Option<from_lesson::MadeFrom>,
    /// The notes that bear on the open note, when that is a question.
    pub bears: Option<Entity<bears::BearsOn>>,
    pub menu_open: bool,
    /// "More" was clicked under the readings.
    all_readings: bool,
    /// The open note was not in the list when it was opened (a related note that the view leaves out), so a fresh
    /// list without it says nothing about it.
    unlisted: bool,
    /// Focus for list keys (Delete moves the selected note to the Trash).
    pub focus: FocusHandle,
    /// The side panel, where the keyboard goes when a note is opened with it.
    pub panel: FocusHandle,
    /// The row the keyboard came from; closing the note goes back to it.
    came_from: Option<FocusHandle>,
    /// Notes moved to the Trash and not brought back ("Moved to trash · Undo"). The Trash page has them too.
    pub trashed: Vec<EntryId>,
    deleting: bool,
    /// The note whose reading is being looked for after "Try again" or "Look again".
    looking_again: Option<EntryId>,
    /// The readings it had before, until the new ones can be compared with them.
    had: Option<(EntryId, Vec<ResourceId>)>,
    /// Looking again came to nothing new for this note.
    nothing_better: Option<EntryId>,
    /// Several notes to do something with, in the order they were picked. They stay picked while others are looked for.
    pub picked: Vec<EntrySummary>,
    /// Where Shift picks from.
    pick_from: Option<EntryId>,
    /// An essay is being made of them.
    gathering: bool,
    /// The new notes, one at a time.
    pub review: Option<Entity<Review>>,
    /// Two unrelated notes set side by side.
    pub pairing: Option<Entity<pair::PairView>>,
    /// Notes being changed. They wait here while another is looked at.
    forms: HashMap<EntryId, (Entity<NoteForm>, Subscription)>,
    /// The form that was cancelled last, with what was typed in it.
    dropped: Option<Entity<NoteForm>>,
    _load: Option<Task<()>>,
    _more: Option<Task<()>>,
    _detail: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl BookScreen {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Search notes"));
        let sub = cx.subscribe_in(&filter, window, |this, _, ev: &InputEvent, _, cx| {
            if let InputEvent::Change = ev {
                this.unlisted = false;
                this.start_over(cx);
            }
        });
        let events = cb_ui_kit::events::subscribe(cx, |this: &mut BookScreen, ev, cx| {
            use cb_types::CoreEvent as E;
            let touched = match ev {
                E::EntryCreated(_) | E::ListsChanged => {
                    this.reload(cx);
                    None
                }
                E::EntryRemoved(id) => {
                    if this.selected == Some(*id) {
                        this.unlisted = false;
                    }
                    this.follow_picked(*id, None, cx);
                    this.reload(cx);
                    None
                }
                E::EntryUpdated(s) => {
                    this.follow_picked(s.id, Some(s), cx);
                    if let Some(row) = this.entries.iter_mut().find(|e| e.id == s.id) {
                        let reordered = row.pinned != s.pinned;
                        // Reworded, usually: the row changes where it is; pinning moves it to or from the top.
                        row.clone_from(s);
                        if reordered {
                            this.reload(cx);
                        } else {
                            cx.notify();
                        }
                    } else if s.pinned {
                        this.reload(cx);
                    }
                    Some(s.id)
                }
                E::EntryRestored(id) => {
                    // Maybe on the Trash page.
                    this.trashed.retain(|t| t != id);
                    this.reload(cx);
                    None
                }
                E::Stage { entry, stage: stage @ (Stage::Retrieve | Stage::Rank), state } => {
                    let over = !matches!(state, StageState::Pending | StageState::Running { .. });
                    if *stage == Stage::Rank && over && this.looking_again == Some(*entry) {
                        this.looking_again = None;
                    }
                    Some(*entry)
                }
                // The line that leads back to its chapter.
                E::LessonsChanged => this.selected.filter(|_| this.made_from.is_some()),
                E::RefinementReady { entry, .. } | E::Resources { entry, .. } | E::Related { entry, .. } => Some(*entry),
                _ => None,
            };
            if let Some(id) = touched.filter(|id| this.selected == Some(*id)) {
                this.load_detail(id, cx);
            }
        });
        let mut s = BookScreen {
            view: BookView::All,
            filter,
            entries: Vec::new(),
            total: 0,
            rows: list::Rows::new(),
            fresh: true,
            loading_more: false,
            selected: None,
            detail: None,
            made_from: None,
            bears: None,
            menu_open: false,
            all_readings: false,
            unlisted: false,
            focus: cx.focus_handle(),
            panel: cx.focus_handle(),
            came_from: None,
            trashed: Vec::new(),
            deleting: false,
            looking_again: None,
            had: None,
            nothing_better: None,
            picked: Vec::new(),
            pick_from: None,
            gathering: false,
            review: None,
            pairing: None,
            forms: HashMap::new(),
            dropped: None,
            _load: None,
            _more: None,
            _detail: None,
            _subs: vec![sub, events],
        };
        s.reload(cx);
        s
    }

    fn is_listed(&self, id: EntryId) -> bool {
        self.entries.iter().any(|e| e.id == id)
    }

    /// Shows a note in the side panel, opening it.
    pub fn select(&mut self, id: EntryId, cx: &mut Context<Self>) {
        if self.selected != Some(id) {
            self.all_readings = false;
            self.nothing_better = None;
        }
        if !matches!(self.picked.as_slice(), [one] if one.id == id) {
            self.picked.clear();
        }
        self.unlisted = !self.is_listed(id);
        self.selected = Some(id);
        self.tidy_forms(cx);
        self.menu_open = false;
        cb_ui_kit::core(cx).mark_seen(id);
        self.load_detail(id, cx);
        cx.notify();
    }

    /// All the readings of the open note, or the first three.
    pub fn show_all_readings(&mut self, all: bool, cx: &mut Context<Self>) {
        self.all_readings = all;
        cx.notify();
    }

    /// Closes the side panel and puts the keyboard back where it was in the list.
    pub fn close_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picked.clear();
        self.selected = None;
        self.detail = None;
        self.bears = None;
        self.menu_open = false;
        if self.panel.contains_focused(window, cx) {
            let back = self.came_from.take();
            match back.as_ref().and_then(|row| self.rows.position(row)) {
                Some(ix) => self.go_to_row(ix, window, cx),
                None => self.focus.focus(window, cx),
            }
        }
        cx.notify();
    }

    /// The arrows in the list; Delete, E and Escape there and in the side panel.
    fn on_key(&mut self, ev: &gpui_kit::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let plain = !ev.keystroke.modifiers.modified();
        let on_the_list = self.on_the_list(window);
        if plain && on_the_list && self.walk(&ev.keystroke.key, window, cx) {
            return cx.stop_propagation();
        }
        let held = ev.keystroke.modifiers;
        if on_the_list && held.shift && !held.control && !held.alt && self.pick_along(&ev.keystroke.key, window, cx) {
            return cx.stop_propagation();
        }
        if held.control && !held.shift && !held.alt && ev.keystroke.key == "space" && !ev.is_held {
            // Without Ctrl it is a click on the row, as on any other control.
            if let Some(id) = self.note_in_hand(window) {
                self.pick(id, cx);
                return cx.stop_propagation();
            }
        }
        if self.picked.len() > 1 && plain && (on_the_list || self.panel.contains_focused(window, cx)) {
            match ev.keystroke.key.as_str() {
                "escape" => {
                    self.clear_picked(window, cx);
                    return cx.stop_propagation();
                }
                // Not one of several, when it is all of them that are in view.
                "delete" => return,
                _ => {}
            }
        }
        // In a form the keys are letters.
        let in_a_form = self.editing().is_some() && self.panel.contains_focused(window, cx);
        if in_a_form || (self.selected.is_none() && self.note_in_hand(window).is_none()) {
            return;
        }
        let searching = self.filter.read(cx).focus_handle(cx).is_focused(window);
        match ev.keystroke.key.as_str() {
            "e" if plain && !searching && !ev.is_held => self.edit_note(window, cx),
            // A held key repeats, and the next note is selected after each delete: one press, one note.
            "delete" if on_the_list || self.panel.contains_focused(window, cx) => {
                if !ev.is_held {
                    self.delete_selected(window, cx);
                }
            }
            "escape" if self.menu_open => {
                self.menu_open = false;
                cx.notify();
            }
            "escape" if self.selected.is_some() => self.close_note(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Looks for reading again: no source could be reached, or the person hopes for better. What there is stays until
    /// there is something new.
    pub fn look_again(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        if self.looking_again == Some(id) {
            return;
        }
        self.looking_again = Some(id);
        self.nothing_better = None;
        let detail = self.detail.as_ref().filter(|d| d.summary.id == id);
        self.had = detail.map(|d| (id, reading_ids(d)));
        cx.notify();
        let mut stages = StageSet::of(Stage::Retrieve).union(StageSet::of(Stage::Rank));
        if detail.is_some_and(|d| d.analysis.is_none()) {
            // Nobody knows yet what to look for.
            stages = stages.union(StageSet::of(Stage::Analyze));
        }
        let pending = cb_ui_kit::core(cx).enrich(id, stages, true);
        cx.spawn_in(window, async move |this, cx| {
            let r = pending.await;
            this.update_in(cx, |s, window, cx| {
                if let Err(e) = r {
                    s.looking_again = None;
                    set_status(window, cx, format!("Couldn't look for reading: {}", e.title));
                }
                if s.selected == Some(id) {
                    s.load_detail(id, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn load_detail(&mut self, id: EntryId, cx: &mut Context<Self>) {
        let core = cb_ui_kit::core(cx);
        let pending = core.entry_detail(id);
        self._detail = Some(cx.spawn(async move |this, cx| {
            if let Ok(d) = pending.await {
                // Read before the note is shown, so that nothing moves.
                let made_from = match &d {
                    Some(d) if from_lesson::may_be(&d.origin) => {
                        from_lesson::made_from(core, cb_types::WorkRef::Note(id)).await
                    }
                    _ => None,
                };
                this.update(cx, |s, cx| {
                    if s.selected == Some(id) {
                        s.compare(id, d.as_ref());
                        s.made_from = made_from;
                        s.detail = d;
                        s.gather(cx);
                        cx.notify();
                    }
                })
                .ok();
            }
        }));
    }

    /// After looking again: are these other readings than before?
    fn compare(&mut self, id: EntryId, d: Option<&EntryDetail>) {
        if self.looking_again == Some(id) {
            return; // Not done yet.
        }
        let Some((_, had)) = self.had.take_if(|(of, _)| *of == id) else { return };
        let found = d.is_some_and(|d| {
            let failed = |s: &cb_types::StageView| {
                s.stage == Stage::Retrieve && matches!(s.state, StageState::Failed { .. })
            };
            d.stages.iter().any(failed) || reading_ids(d).iter().any(|r| !had.contains(r))
        });
        self.nothing_better = (!had.is_empty() && !found).then_some(id);
    }

    /// Shows the new notes one at a time.
    pub fn start_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.weak_entity();
        let close = move |window: &mut Window, cx: &mut gpui_kit::App| {
            // Asked from within the review, which is part of this page.
            let me = me.clone();
            window.defer(cx, move |window, cx| {
                me.update(cx, |b, cx| {
                    b.review = None;
                    b.focus.focus(window, cx);
                    b.reload(cx);
                    cx.notify();
                })
                .ok();
            });
        };
        let focus = self.focus.clone();
        let page = cx.entity_id();
        self.review = Some(cx.new(|cx| Review::new(page, focus, Rc::new(close), cx)));
        self.pairing = None;
        self.menu_open = false;
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Sets two unrelated notes side by side so the author can see what sits between them.
    pub fn start_pairing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let me = cx.weak_entity();
        let close = {
            let me = me.clone();
            move |window: &mut Window, cx: &mut gpui_kit::App| {
                let me = me.clone();
                window.defer(cx, move |window, cx| {
                    me.update(cx, |b, cx| {
                        b.pairing = None;
                        b.focus.focus(window, cx);
                        cx.notify();
                    })
                    .ok();
                });
            }
        };
        let open_note = {
            let me = me.clone();
            move |id: EntryId, window: &mut Window, cx: &mut gpui_kit::App| {
                let me = me.clone();
                window.defer(cx, move |window, cx| {
                    me.update(cx, |b, cx| {
                        b.pairing = None;
                        b.select(id, cx);
                        b.panel.focus(window, cx);
                    })
                    .ok();
                });
            }
        };
        let make_essay = {
            let me = me.clone();
            move |notes: Vec<EntrySummary>, window: &mut Window, cx: &mut gpui_kit::App| {
                let me = me.clone();
                window.defer(cx, move |window, cx| {
                    me.update(cx, |b, cx| {
                        b.pairing = None;
                        b.essay_from(notes, None, window, cx);
                    })
                    .ok();
                });
            }
        };
        let initial = if self.view == BookView::All && self.filter.read(cx).value().trim().is_empty() {
            self.entries.clone()
        } else {
            Vec::new()
        };
        let focus = self.focus.clone();
        let page = cx.entity_id();
        self.pairing = Some(cx.new(|cx| {
            pair::PairView::new(page, focus, initial, Rc::new(close), Rc::new(open_note), Rc::new(make_essay), cx)
        }));
        self.review = None;
        self.menu_open = false;
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub fn set_view(&mut self, v: BookView, cx: &mut Context<Self>) {
        self.view = v;
        self.selected = None;
        self.detail = None;
        self.unlisted = false;
        self.start_over(cx);
    }

    fn patch(&mut self, id: EntryId, p: EntryPatch, done: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        let pending = cb_ui_kit::core(cx).patch_entry(id, p);
        cx.spawn_in(window, async move |this, cx| {
            let r = pending.await;
            this.update_in(cx, |s, window, cx| {
                match r {
                    Ok(_) => set_status(window, cx, done),
                    Err(e) => set_status(window, cx, format!("Couldn't change the note: {}", e.title)),
                }
                s.reload(cx);
                if let Some(id) = s.selected {
                    s.load_detail(id, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn insert_in_essay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.detail.as_ref() else { return };
        let (id, kind) = (d.summary.id, d.summary.kind);
        let Some(essay) = last_essay(cx) else {
            set_status(window, cx, "Open an essay first");
            return;
        };
        let title = essay.read(cx).title();
        essay.update(cx, |e, cx| e.insert_note(id, kind, window, cx));
        set_status(window, cx, format!("Inserted in {title}"));
    }

    /// Asks for a rewording of a note that shows the person's own words.
    pub fn reword(&mut self, id: EntryId, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        let asked = cb_ui_kit::core(cx).refine(id, RefineStyle::Clarify);
        cx.spawn_in(window, async move |this, cx| {
            let asked = asked.await;
            this.update_in(cx, |_, window, cx| match asked {
                Ok(()) => set_status(window, cx, "Rewording…"),
                Err(e) => set_status(window, cx, format!("Couldn't reword the note: {}", e.title)),
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub fn open_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        let Some(d) = self.detail.clone() else { return };
        let me = cx.entity().downgrade();
        let dlg = cx.new(|cx| NoteHistory::new(d, me, window, cx));
        let focus = dlg.read(cx).focus.clone();
        with_workspace(window, cx, move |ws, window, cx| {
            ws.show_overlay(ScreenView { view: dlg.into(), focus: Some(focus) }, window, cx)
        });
        cx.notify();
    }

    /// Moves the note of the row the keyboard is on, or the open one, to the Trash (soft delete; Restore undoes it). The
    /// next row takes its place.
    pub fn delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu_open = false;
        let in_hand = self.note_in_hand(window);
        let Some(id) = in_hand.or(self.selected).filter(|_| !self.deleting) else { return };
        self.deleting = true;
        let ix = self.entries.iter().position(|e| e.id == id);
        let pending = cb_ui_kit::core(cx).delete_entry(id, DeleteMode::SoftDelete);
        cx.spawn_in(window, async move |this, cx| {
            let r = pending.await;
            this.update_in(cx, |s, window, cx| {
                s.deleting = false;
                match r {
                    Ok(()) => {
                        let was_in_hand = in_hand.is_some() && s.note_in_hand(window) == in_hand;
                        let before = s.entries.len();
                        s.entries.retain(|e| e.id != id);
                        s.total = s.total.saturating_sub((before - s.entries.len()) as u64);
                        s.trashed.push(id);
                        let last = s.entries.len().saturating_sub(1);
                        let next = ix.map(|ix| ix.min(last)).filter(|ix| *ix < s.entries.len());
                        if s.selected == Some(id) {
                            s.selected = None;
                            s.detail = None;
                            if let Some(next) = next {
                                s.select(s.entries[next].id, cx);
                            }
                        }
                        if was_in_hand {
                            match next {
                                Some(next) => s.go_to_row(next, window, cx),
                                None => s.focus.focus(window, cx),
                            }
                        }
                        set_status(window, cx, "Moved to trash");
                        cx.notify();
                    }
                    Err(e) => set_status(window, cx, format!("Couldn't delete the note: {}", e.title)),
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Brings back every note in `trashed`.
    pub fn undo_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = std::mem::take(&mut self.trashed);
        if ids.is_empty() {
            return;
        }
        let core = cb_ui_kit::core(cx);
        cx.spawn_in(window, async move |this, cx| {
            let (mut back, mut failed) = (Vec::new(), Vec::new());
            for id in ids {
                match core.delete_entry(id, DeleteMode::Restore).await {
                    Ok(()) => back.push(id),
                    Err(e) => failed.push((id, e)),
                }
            }
            this.update_in(cx, |s, window, cx| {
                match failed.first() {
                    Some((_, e)) => set_status(window, cx, format!("Couldn't restore the note: {}", e.title)),
                    None => set_status(window, cx, "Restored"),
                }
                // What did not come back can be tried again.
                s.trashed.splice(0..0, failed.into_iter().map(|(id, _)| id));
                if let Some(id) = back.last() {
                    s.select(*id, cx);
                }
                s.reload(cx);
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Called by the Version history dialog after a restore.
    pub fn refresh_selected(&mut self, cx: &mut Context<Self>) {
        self.reload(cx);
        if let Some(id) = self.selected {
            self.load_detail(id, cx);
        }
    }

    fn render_menu(&self, s: &EntrySummary, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, pinned, archived, private) = (s.id, s.pinned, s.archived, s.private);
        let waits = self.detail.as_ref().is_some_and(waits_for_ai);
        let can_look = !private && !waits && !crate::online::is_offline(cx);
        let text = s.display_text.clone();
        // Their own words are shown: they changed them, or wanted to see them.
        let can_reword = !s.kind.is_verbatim()
            && !waits
            && self.detail.as_ref().is_some_and(|d| d.headline == HeadlinePref::Original);
        let item = |id: &'static str, label: &'static str| menu_item(id, label.into());
        let essay = last_essay(cx).map(|e| (e.read(cx).title(), e));
        div()
            .mx(px(12.))
            .p(px(4.))
            .flex()
            .flex_col()
            .rounded(px(8.))
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            .child(
                item("m-edit", "Edit")
                    .justify_between()
                    .child(shell::kbd("E"))
                    .on_click(cx.listener(|b, _, window, cx| b.edit_note(window, cx))),
            )
            .children(can_reword.then(|| {
                item("m-reword", "Reword").on_click(cx.listener(move |b, _, window, cx| b.reword(id, window, cx)))
            }))
            .child(item("m-history", "Version history…").on_click(cx.listener(|b, _, window, cx| b.open_history(window, cx))))
            .children(essay.map(|(title, essay)| {
                menu_item("m-aside", format!("Set aside for “{}”", cut(&title, 26)).into()).on_click(cx.listener(
                    move |b, _, window, cx| {
                        b.menu_open = false;
                        essay.update(cx, |e, cx| e.set_aside(vec![id], window, cx));
                        cx.notify();
                    },
                ))
            }))
            .child(item("m-copy", "Copy text").on_click(cx.listener(move |b, _, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                b.menu_open = false;
                set_status(window, cx, "Copied");
                cx.notify();
            })))
            .children(can_look.then(|| {
                item("m-look", "Look for reading again")
                    .on_click(cx.listener(move |b, _, window, cx| b.look_again(id, window, cx)))
            }))
            // Being private is no more than this: notes are always kept on this PC.
            .child(item("m-private", if private { "Look online for reading" } else { "Don't look online for reading" }).on_click(cx.listener(
                move |b, _, window, cx| {
                    let done = if private {
                        "No longer private"
                    } else {
                        concat!("Private: ", cb_types::app_name!(), " doesn't look online for reading about it")
                    };
                    b.patch(id, EntryPatch { private: Some(!private), ..Default::default() }, done, window, cx)
                },
            )))
            .child(item("m-pin", if pinned { "Unpin" } else { "Pin" }).on_click(cx.listener(move |b, _, window, cx| {
                let done = if pinned { "Unpinned" } else { "Pinned" };
                b.patch(id, EntryPatch { pinned: Some(!pinned), ..Default::default() }, done, window, cx)
            })))
            .child(item("m-archive", if archived { "Unarchive" } else { "Archive" }).on_click(cx.listener(
                move |b, _, window, cx| {
                    let done = if archived { "Unarchived" } else { "Archived" };
                    b.patch(id, EntryPatch { archived: Some(!archived), ..Default::default() }, done, window, cx)
                },
            )))
            .child(item("m-delete", "Delete").on_click(cx.listener(|b, _, window, cx| b.delete_selected(window, cx))))
    }

    fn render_detail(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let Some(d) = &self.detail else {
            return div().into_any_element(); // Loading, for a moment.
        };
        let prose = cb_ui_kit::families(cx).prose;
        let s = &d.summary;
        let id = s.id;
        let quote = matches!(s.kind, EntryKind::Quote | EntryKind::Excerpt);
        let date = relative_date(s.created_at, Timestamp::now());
        let essay_title = last_essay(cx).map(|e| e.read(cx).title());
        let headline = div()
            .font_family(prose.clone())
            .text_size(px(19.))
            .line_height(px(28.))
            .text_color(c(colors::TEXT_STRONG))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|b, ev: &gpui_kit::MouseDownEvent, window, cx| {
                    if ev.click_count == 2 {
                        // Or the click would take the keyboard out of the form again.
                        window.prevent_default();
                        cx.stop_propagation();
                        b.edit_note(window, cx);
                    }
                }),
            )
            .child(crate::source::words(&s.display_text));
        let headline = if quote { headline.italic() } else { headline };
        let tags = s.tags.iter().take(5).enumerate().map(|(ix, t)| {
            let name = t.name.clone();
            let filter = self.filter.clone();
            shell::pressable(div().id(("tag", ix)), Role::Button, format!("Show notes tagged {name}"))
                .px(px(8.))
                .h(px(22.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .bg(c(colors::TAG))
                .text_size(px(12.))
                .text_color(c(colors::TEXT_NAV))
                .child(format!("#{name}"))
                .on_click(cx.listener(move |b, _, window, cx| {
                    filter.update(cx, |f, cx| f.set_value(format!("#{name}"), window, cx));
                    b.reload(cx);
                }))
        });
        let tags: Vec<_> = tags.collect();
        // Ranking finished with nothing kept: the note had nothing to read further about (shown quietly).
        let is_offline = crate::online::is_offline(cx);
        let held = is_offline || s.private || waits_for_ai(d);
        let looking =
            self.looking_again == Some(d.summary.id) || (!held && under_way(d, &[Stage::Retrieve, Stage::Rank]));
        let nothing_to_read = !looking
            && d.resources.is_empty()
            && d.stages.iter().any(|s| s.stage == Stage::Rank && s.state == StageState::Done);
        let private = s.private && d.resources.is_empty();
        let offline = is_offline && !looking && !private && !nothing_to_read && d.resources.is_empty();
        let can_look = !s.private && !looking && !is_offline && !waits_for_ai(d);
        // No source answered (no internet, usually). The core tries again at the next start.
        let unreachable = !looking
            && !is_offline
            && !private
            && d.stages.iter().any(|s| s.stage == Stage::Retrieve && matches!(s.state, StageState::Failed { .. }));
        let related = d.related.iter().take(3).enumerate().map(|(ix, r)| {
            let rid = r.id;
            let text = if r.excerpt.is_empty() { r.title.clone() } else { r.excerpt.clone() };
            shell::pressable(div().id(("related-note", ix)), Role::Button, text.clone())
                .py(px(4.))
                .flex()
                .flex_row()
                .gap(px(8.))
                .rounded(px(5.))
                .hover(|s| s.bg(c(colors::HOVER)))
                .child(shell::icon(IconName::FileText, 14., colors::TEXT_MUTED))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.5))
                        .line_height(px(19.))
                        .text_color(c(colors::TEXT_BODY))
                        .line_clamp(2)
                        .child(text),
                )
                .on_click(cx.listener(move |b, _, _, cx| b.select(rid, cx)))
        });
        let related: Vec<_> = related.collect();
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(44.))
                    .pl(px(20.))
                    .pr(px(10.))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(shell::icon(kind_icon(s.kind), 14., colors::TEXT_STATUS))
                    .child(div().text_size(px(12.5)).text_color(c(colors::TEXT_NAV)).child(kind_name(s.kind)))
                    .child(div().flex_1().text_size(px(12.5)).text_color(c(colors::TEXT_MUTED)).child(format!("· {date}")))
                    .children(used_in(&d.placements).map(|used| used_mark("used-in", used)))
                    .child(
                        Button::new("more")
                            .icon(IconName::Ellipsis)
                            .xsmall()
                            .ghost()
                            .tooltip("More actions")
                            .aria_expanded(self.menu_open)
                            .on_click(cx.listener(|b, _, _, cx| {
                                b.menu_open = !b.menu_open;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("close-note")
                            .icon(IconName::X)
                            .xsmall()
                            .ghost()
                            .tooltip("Close (Esc)")
                            .on_click(cx.listener(|b, _, window, cx| b.close_note(window, cx))),
                    ),
            )
            .children(self.menu_open.then(|| self.render_menu(s, cx)))
            .children(self.render_dropped(id, cx).map(|line| div().px(px(20.)).child(line)))
            .child(
                div()
                    .px(px(20.))
                    .pt(px(8.))
                    .pb(px(20.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(headline)
                    .children(s.author.clone().filter(|a| quote && !s.display_text.contains(a.as_str())).map(|a| {
                        div().text_size(px(14.5)).text_color(c(colors::TEXT_STATUS)).child(format!("— {a}"))
                    }))
                    .children(crate::source::line(d))
                    .children(crate::source::watched(d))
                    .children(self.made_from.as_ref().map(from_lesson::row))
                    .children(waiting(d).map(|text| quiet_status("note-waits", text)))
                    // In the place of the tags, which come with the rewording.
                    .children((s.tags.is_empty() && under_way(d, &[Stage::Analyze])).then(|| {
                        let line = div().h(px(22.)).flex().items_center();
                        line.children((!quote).then(|| quiet_status("rewording", "Rewording…")))
                    }))
                    .children((!s.tags.is_empty()).then(|| div().flex().flex_row().flex_wrap().gap(px(6.)).children(tags)))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(6.))
                            .child(
                                Button::new("insert-in-essay")
                                    .icon(IconName::CornerDownLeft)
                                    .label("Insert in essay")
                                    .small()
                                    .primary()
                                    .tooltip(match &essay_title {
                                        Some(t) => format!("Insert in {t}"),
                                        None => "Open an essay first".to_string(),
                                    })
                                    .on_click(cx.listener(|b, _, window, cx| b.insert_in_essay(window, cx))),
                            )
                            .child(
                                Button::new("discuss")
                                    .icon(IconName::MessageCircle)
                                    .label("Discuss")
                                    .small()
                                    .outline()
                                    .on_click(move |_, window, cx| start_and_open(Seed::Entry(id), None, |_, _| {}, window, cx)),
                            ),
                    )
                    // The readings come last and late, so nothing is under them that would move.
                    .children(self.bears.clone())
                    .children((self.bears.is_none() && !related.is_empty()).then(|| {
                        div()
                            .pt(px(12.))
                            .border_t_1()
                            .border_color(c(colors::BORDER))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(section_label("Related"))
                            .children(related)
                    }))
                    .children((!d.resources.is_empty() || nothing_to_read || unreachable || looking || offline || private).then(|| {
                        div()
                            .pt(px(12.))
                            .border_t_1()
                            .border_color(c(colors::BORDER))
                            .flex()
                            .flex_col()
                            .gap(px(10.))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(section_label("Further reading"))
                                    .children((can_look && !unreachable).then(|| {
                                        shell::icon_button("look-for-more", IconName::RotateCcw, 24., colors::TEXT_MUTED, "Look again")
                                            .on_click(cx.listener(move |b, _, window, cx| b.look_again(id, window, cx)))
                                    })),
                            )
                            .children(private.then(|| shell::muted(concat!("This note is private, so ", cb_types::app_name!(), " doesn't look online for reading about it."))))
                            // The core looks for it by itself once that is off.
                            .children(offline.then(|| crate::online::offline_note(|_, _| {})))
                            .children((self.nothing_better == Some(id)).then(|| {
                                div().id("nothing-better").role(Role::Status).child(shell::muted("Nothing better found."))
                            }))
                            .children(nothing_to_read.then(|| shell::muted("Nothing to read further here.")))
                            .children(unreachable.then(|| {
                                unreachable_note(cx.listener(move |b, _, window, cx| b.look_again(id, window, cx)))
                            }))
                            .child(readings(&d.resources, crate::reading::from_note(d), self.all_readings, cx.listener(|b, _, _, cx| {
                                b.show_all_readings(!b.all_readings, cx)
                            })))
                            .children(looking.then(|| quiet_status("looking-for-reading", LOOKING)))
                    })),
            )
            .into_any_element()
    }

    fn render_row(
        &self,
        ix: usize,
        e: &EntrySummary,
        focus: &FocusHandle,
        now: Timestamp,
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let prose = cb_ui_kit::families(cx).prose;
        let id = e.id;
        let on = Some(id) == self.selected || self.is_picked(id);
        let quote = matches!(e.kind, EntryKind::Quote | EntryKind::Excerpt);
        let one_line = e.display_text.lines().next().unwrap_or_default().to_string();
        let text = div()
            .min_w_0()
            .truncate()
            .text_color(c(if on { colors::TEXT_STRONG } else { colors::TEXT_BODY }))
            .child(one_line.clone());
        let text = if quote {
            text.font_family(prose).italic().text_size(px(15.))
        } else {
            text.text_size(px(13.5))
        };
        shell::pressable(div().id(("book-row", ix)), Role::ListItem, format!("{}: {one_line}", kind_name(e.kind)))
            .track_focus(focus)
            .aria_selected(on)
            .relative()
            .mx(px(8.))
            .h(px(44.))
            .px(px(12.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .rounded(px(7.))
            .hover(|s| s.bg(c(colors::HOVER)))
            .when_sel(on)
            .children(on.then(|| div().absolute().left_0().top(px(14.)).w(px(3.)).h(px(16.)).rounded(px(2.)).bg(c(colors::SELECTED_BAR))))
            .child(shell::icon(kind_icon(e.kind), 15., if on { colors::TEXT_STATUS } else { colors::TEXT_MUTED }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_baseline()
                    .gap(px(6.))
                    .overflow_hidden()
                    .child(text)
                    // On a narrow page the words need the room.
                    .children(e.author.clone().filter(|a| quote && !narrow && !one_line.contains(a.as_str())).map(|a| {
                        div().flex_none().text_size(px(12.5)).text_color(c(colors::TEXT_MUTED)).child(format!("— {a}"))
                    })),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(c(if on { colors::TEXT_STATUS } else { colors::TEXT_MUTED }))
                    .child(relative_date(e.created_at, now)),
            )
            .on_click(cx.listener(move |b, ev: &gpui_kit::ClickEvent, window, cx| b.on_row(id, ev, window, cx)))
    }
}

fn menu_item(id: &'static str, label: SharedString) -> gpui_kit::Stateful<gpui_kit::Div> {
    shell::pressable(div().id(id), Role::MenuItem, label.clone())
        .h(px(28.))
        .px(px(10.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .text_size(px(13.))
        .hover(|s| s.bg(c(colors::HOVER)))
        .child(label)
}

/// Why a note is not reworded yet, when it is the PC's doing: nothing is wrong, and it goes on by itself.
fn waiting(d: &EntryDetail) -> Option<&'static str> {
    d.stages.iter().find_map(|s| match s.state {
        StageState::Waiting(WaitReason::OnBattery) => Some("Will be reworded when the PC is plugged in."),
        StageState::Waiting(WaitReason::FullScreen) => Some("Will be reworded when no other program fills the screen."),
        _ => None,
    })
}

const LOOKING: &str = "Looking for reading…";

/// Whether one of these stages is still to be done or being done.
fn under_way(d: &EntryDetail, stages: &[Stage]) -> bool {
    d.stages
        .iter()
        .any(|s| stages.contains(&s.stage) && matches!(s.state, StageState::Pending | StageState::Running { .. }))
}

/// A quiet line that tells how things stand, also to a screen reader.
fn quiet_status(id: &'static str, text: &'static str) -> impl IntoElement {
    div().id(id).role(Role::Status).aria_label(text).child(shell::muted(text))
}

/// There is no AI to say what the note is about, so nothing can be looked for yet. The sidebar says so.
fn waits_for_ai(d: &EntryDetail) -> bool {
    d.stages.iter().any(|s| s.state == StageState::Waiting(WaitReason::ModelUnavailable))
}

fn reading_ids(d: &EntryDetail) -> Vec<ResourceId> {
    d.resources.iter().map(|r| r.resource.id).collect()
}

/// What the palette offers while the Common Book is in front.
pub(crate) fn palette_commands() -> Vec<PageCommand> {
    vec![
        PageCommand {
            label: "Go through new notes",
            about: |screen, _| matches!(screen, Screen::Book),
            action: Rc::new(GoThroughNew),
        },
        PageCommand {
            label: "Put two notes together",
            about: |screen, _| matches!(screen, Screen::Book),
            action: Rc::new(PairNotes),
        },
    ]
}

fn section_label(text: &'static str) -> gpui_kit::Div {
    div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(c(colors::TEXT_STATUS)).child(text)
}

impl Render for BookScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(review) = &self.review {
            let keys = review.clone();
            return div()
                .size_full()
                .key_context(CONTEXT)
                .track_focus(&self.focus)
                // Not `GoThroughNew`: beginning again would forget where they are and what Undo takes back.
                .on_action(cx.listener(|b, _: &PairNotes, window, cx| b.start_pairing(window, cx)))
                .on_key_down(move |ev, window, cx| keys.update(cx, |r, cx| r.on_key(ev, window, cx)))
                .child(review.clone());
        }
        if let Some(pairing) = &self.pairing {
            let (keys, again) = (pairing.clone(), pairing.clone());
            return div()
                .size_full()
                .key_context(CONTEXT)
                .track_focus(&self.focus)
                .on_action(cx.listener(|b, _: &GoThroughNew, window, cx| b.start_review(window, cx)))
                // Another two on the same page, which knows the pairs that were seen.
                .on_action(move |_: &PairNotes, _, cx| again.update(cx, |p, cx| p.draw(cx)))
                .on_key_down(move |ev, window, cx| keys.update(cx, |p, cx| p.on_key(ev, window, cx)))
                .child(pairing.clone());
        }
        let wide = crate::page_width(cx.entity_id(), window, cx);
        let narrow = wide < NARROW;
        let several = self.picked.len() > 1;
        let open = self.selected.is_some() || several;
        // The note lies over the list then. Several are picked in the list, so that stays in sight.
        let over = wide < PANEL + BESIDE_PANEL;
        let new_ones = self.view == BookView::Inbox && !self.entries.is_empty();
        let can_pair = self.view != BookView::ToRead && self.entries.len() >= 2 && !new_ones && !narrow;
        let beside = if open && !over { PANEL } else { 0. } + if new_ones { 110. } else if can_pair { 100. } else { 0. };
        let (tabs, rest) = self.view.that_fit(wide - 32. - beside);
        let tabs = tabs.into_iter().map(|v| {
            let on = v == self.view;
            shell::pressable(div().id(v.label()), Role::Tab, v.label())
                .aria_selected(on)
                .h(px(26.))
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .text_size(px(12.5))
                .text_color(c(if on { colors::TEXT_STRONG } else { colors::TEXT_NAV }))
                .hover(|s| s.bg(c(colors::HOVER)))
                .when_sel(on)
                .child(v.short())
                .on_click(cx.listener(move |b, _, _, cx| b.set_view(v, cx)))
        });
        let tabs: Vec<_> = tabs.collect();
        let me = cx.weak_entity();
        let more_views = (!rest.is_empty()).then(|| {
            Button::new("book-more-views").icon(IconName::Ellipsis).small().ghost().tooltip("More").dropdown_menu(
                move |menu, _, _| {
                    rest.iter().fold(menu, |menu, &v| {
                        let me = me.clone();
                        menu.item(PopupMenuItem::new(v.short()).on_click(move |_, _, cx| {
                            me.update(cx, |b, cx| b.set_view(v, cx)).ok();
                        }))
                    })
                },
            )
        });
        let now = Timestamp::now();
        self.follow_rows(cx);
        let tab_row = self.tab_row(window);
        let item =
            cx.processor(move |b: &mut Self, ix, _: &mut Window, cx| b.render_item(ix, tab_row, now, narrow, cx));
        let to_read = (self.view == BookView::ToRead).then(|| {
            let me = cx.weak_entity();
            let on_note = move |id, _: &mut Window, cx: &mut gpui_kit::App| _ = me.update(cx, |b, cx| b.select(id, cx));
            let filter = self.filter.read(cx).value().to_string();
            let page = crate::reading::page(&filter, on_note, cx);
            cb_ui_kit::scrolls(div().id("to-read").flex_1().min_h_0().pb(px(16.)).child(page))
        });
        let none = (to_read.is_none() && self.entries.is_empty()).then(|| {
            let none = if self.view == BookView::Archived { "No archived notes." } else { "No notes here yet." };
            div().p(px(20.)).child(shell::muted(none))
        });
        let undo = (!self.trashed.is_empty()).then(|| {
            let (what, undo) = match self.trashed.len() {
                1 => ("Moved to trash".to_string(), "Undo: bring the note back"),
                n => (format!("{n} notes moved to trash"), "Undo: bring the notes back"),
            };
            offer_line(what, "undo-delete", "Undo", undo, cx.listener(|b, _, window, cx| b.undo_delete(window, cx)))
        });
        let lines = undo.into_iter().chain(self.render_waiting_form(cx)).map(|line| div().mx(px(16.)).mb(px(4.)).child(line));
        let lines: Vec<_> = lines.collect();
        let panel = open.then(|| {
            let panel = div()
                .id("book-detail")
                .role(Role::Complementary)
                .aria_label("Note")
                .track_focus(&self.panel)
                .bg(c(colors::RIGHT_PANEL))
                .border_color(c(colors::BORDER));
            let panel = match (over, several) {
                (false, _) => panel.w(px(PANEL)).flex_none().h_full().border_l_1(),
                (true, true) => panel.w_full().flex_none().border_t_1(),
                (true, false) => panel.absolute().size_full().top_0().left_0().rounded(px(10.)).occlude(),
            };
            panel.child(match self.editing() {
                // These two have a part of their own that scrolls.
                _ if several => self.render_picked(over, cx),
                Some(form) => form.clone().into_any_element(),
                None => {
                    let note = div().id("book-note").size_full().child(self.render_detail(cx));
                    cb_ui_kit::scrolls(note).into_any_element()
                }
            })
        });
        let (below, beside) = if over { (panel, None) } else { (None, panel) };
        div()
            .size_full()
            .key_context(CONTEXT)
            .relative()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_action(cx.listener(|b, _: &GoThroughNew, window, cx| b.start_review(window, cx)))
            .on_action(cx.listener(|b, _: &PairNotes, window, cx| b.start_pairing(window, cx)))
            .on_key_down(cx.listener(|b, ev: &gpui_kit::KeyDownEvent, window, cx| b.on_key(ev, window, cx)))
            .child(shell::page_header(
                "Common Book",
                div().w(px((wide - 150.).clamp(120., 300.))).child(
                    Input::new(&self.filter)
                        .small()
                        .aria_label("Search notes")
                        .prefix(shell::icon(IconName::Search, 14., colors::TEXT_MUTED)),
                ),
            ))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .h_full()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id("book-views")
                                    .role(Role::TabList)
                                    .aria_label("Show")
                                    .px(px(16.))
                                    .py(px(8.))
                                    .flex()
                                    .flex_row()
                                    .gap(px(2.))
                                    .children(tabs)
                                    .children(more_views)
                                    .children(new_ones.then(|| {
                                        div().flex_1().flex().justify_end().child(
                                            Button::new("one-at-a-time")
                                                .label("One at a time")
                                                .small()
                                                .ghost()
                                                .tooltip("Go through the new notes one by one")
                                                .on_click(cx.listener(|b, _, window, cx| b.start_review(window, cx))),
                                        )
                                    }))
                                    .children(can_pair.then(|| {
                                        div().flex_1().flex().justify_end().child(
                                            Button::new("pair-two")
                                                .label("Pair two")
                                                .small()
                                                .ghost()
                                                .tooltip("Set two unrelated notes side by side (Ctrl+Alt+R)")
                                                .on_click(cx.listener(|b, _, window, cx| b.start_pairing(window, cx))),
                                        )
                                    })),
                            )
                            .children(lines)
                            .child(
                                div()
                                    .id("book-list")
                                    .role(Role::List)
                                    .aria_label(if to_read.is_some() { "Readings" } else { "Notes" })
                                    .flex_1()
                                    .min_h_0()
                                    .flex()
                                    .flex_col()
                                    .children(none)
                                    .child(match to_read {
                                        Some(readings) => readings.into_any_element(),
                                        None => {
                                            let rows = gpui_kit::list(self.rows.state.clone(), item).flex_1().min_h_0();
                                            let page = div().flex_1().min_h_0().flex().flex_col().child(rows.pb(px(16.)));
                                            cb_ui_kit::around("book-rows", &self.rows.state, page).into_any_element()
                                        }
                                    }),
                            ),
                    )
                    .children(beside),
            )
            .children(below)
    }
}

trait SelExt: Sized {
    fn when_sel(self, on: bool) -> Self;
}
impl SelExt for gpui_kit::Stateful<gpui_kit::Div> {
    fn when_sel(self, on: bool) -> Self {
        if on { self.bg(c(colors::SELECTED)) } else { self }
    }
}
