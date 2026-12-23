//! One book: its chapters on the left, and the page one reads (`chapter.rs`).

use std::collections::HashSet;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use cb_api::CoreError;
use cb_text::lessons::place_of;
use cb_types::links::{OwnAddress, own_address};
use cb_types::{
    CoreEvent, CourseId, CourseView, DialogueEvent, LessonPlace, LessonRef, LessonStep, LessonWork, NoteSource, TrashRef,
    file_stem_for,
};
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{Screen, Workspace, shell};
use gpui_kit::assets::IconName;
use gpui_kit::base::TextSelection;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarAxis};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, EntityId, FocusHandle, FontWeight, InteractiveElement as _, IntoElement,
    KeyDownEvent, ParentElement as _, Pixels, Render, Role, ScrollHandle, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, point,
};

use super::adding::{fail, update_from_file};
use super::chapter::Type;
use super::{NextChapter, PreviousChapter, alone};
use crate::{essay_look, say, with_workspace};

/// What changes at the same time is read once.
const GATHER: Duration = Duration::from_millis(50);
/// The page narrower than this shows its chapters in a menu.
const NARROW: f32 = 892.;
/// A menu of more pages than this scrolls.
const LONG: usize = 14;

/// A page of the book.
#[derive(Clone, Debug, PartialEq)]
pub enum Page {
    /// What the lessons say about the book as a whole.
    Front,
    /// A chapter, by its id.
    Chapter(String),
    /// What the person made from chapters and ideas that aren't in the lessons any more.
    Gone,
}

/// What things are called: a book has chapters, a course that one goes through step by step has lessons.
pub(super) struct Call {
    about: &'static str,
    pub all: &'static str,
    pub first: &'static str,
    pub next: &'static str,
    pub page: &'static str,
}

const BOOK: Call = Call {
    about: "About this book",
    all: "Chapters",
    first: "First chapter",
    next: "Next chapter",
    page: "Open the book's page",
};
const COURSE: Call = Call {
    about: "About this course",
    all: "Lessons",
    first: "First lesson",
    next: "Next lesson",
    page: "Open the course's page",
};

/// A line of the list of chapters.
struct Row {
    page: Page,
    name: SharedString,
    here: bool,
    /// Everything in it is done.
    finished: bool,
    /// The part of the lessons that begins with it.
    part: Option<SharedString>,
}

impl Row {
    fn says(&self) -> SharedString {
        if self.finished { format!("{}, done", self.name).into() } else { self.name.clone() }
    }
}

pub struct BookPage {
    pub id: CourseId,
    /// `None` until it is read.
    pub view: Option<CourseView>,
    pub page: Option<Page>,
    /// What is unfolded. It stays so as long as the tab is open.
    unfolded: HashSet<String>,
    pub scroll: ScrollHandle,
    /// The list of chapters, and whether the one that is shown has to be brought into sight there.
    list: ScrollHandle,
    list_to_page: bool,
    /// The step that was opened by hand in this chapter, or that none was to be open.
    pub(super) chosen: Option<Option<LessonStep>>,
    pub focus: FocusHandle,
    pub problem: Option<SharedString>,
    /// The tab it is in.
    tab: EntityId,
    /// Where to go once the lessons are read.
    wanted: Option<LessonRef>,
    /// The idea to be shown when the chapter is drawn next.
    to_idea: Option<String>,
    reading: bool,
    stale: bool,
    _subs: Vec<Subscription>,
}

impl BookPage {
    pub(super) fn new(id: CourseId, tab: EntityId, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        let events = cb_ui_kit::events::subscribe(cx, |this: &mut Self, ev, cx| {
            let changed = match ev {
                CoreEvent::LessonsChanged
                | CoreEvent::ListsChanged
                | CoreEvent::EntryCreated(_)
                | CoreEvent::EntryRemoved(_)
                | CoreEvent::EntryRestored(_)
                | CoreEvent::DocMoved { .. } => true,
                // While a note is worked on it is told of again and again.
                CoreEvent::EntryUpdated(s) => {
                    let shown = |w: &LessonWork| w.what == cb_types::WorkRef::Note(s.id) && w.title == s.title;
                    !this.view.as_ref().is_some_and(|v| v.yours.iter().any(shown))
                }
                CoreEvent::Dialogue(ev) => matches!(
                    ev,
                    DialogueEvent::TurnStarted { .. }
                        | DialogueEvent::TurnFinished { .. }
                        | DialogueEvent::Renamed { .. }
                        | DialogueEvent::Trashed { .. }
                ),
                _ => false,
            };
            if changed {
                this.reload(cx);
            }
        });
        let looks = essay_look::drawn_again(cx);
        let mut page = Self {
            id,
            view: None,
            page: None,
            unfolded: HashSet::new(),
            scroll: ScrollHandle::new(),
            list: ScrollHandle::new(),
            list_to_page: true,
            chosen: None,
            focus: cx.focus_handle(),
            problem: None,
            tab,
            wanted: None,
            to_idea: None,
            reading: false,
            stale: false,
            _subs: vec![events, looks],
        };
        page.reload(cx);
        page
    }

    pub(super) fn reload(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        if std::mem::replace(&mut self.reading, true) {
            return;
        }
        let mut waits = self.view.is_some();
        cx.spawn(async move |this, cx| {
            loop {
                if std::mem::replace(&mut waits, true) {
                    cx.background_executor().timer(GATHER).await;
                }
                let asked = this.update(cx, |this, cx| {
                    this.stale = false;
                    cb_ui_kit::core(cx).course(this.id)
                });
                let Ok(asked) = asked else { return };
                let read = asked.await;
                let again = this.update(cx, |this, cx| {
                    this.was_read(read, cx);
                    this.reading = this.stale;
                    this.stale
                });
                if !again.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    fn was_read(&mut self, read: Result<CourseView, CoreError>, cx: &mut Context<Self>) {
        match read {
            Ok(view) => {
                self.problem = None;
                let at = view.at.clone();
                self.view = Some(view);
                if let Some(at) = self.wanted.take() {
                    self.turn_to(&at, cx);
                } else if self.page.is_none() {
                    self.begin(at, cx);
                } else if !self.page.as_ref().is_some_and(|p| self.pages().contains(p)) {
                    // Their chapter is gone; the core knows where they are in the newer lessons.
                    self.page = Some(at.map_or(Page::Front, |at| Page::Chapter(at.chapter)));
                    (self.chosen, self.list_to_page) = (None, true);
                    self.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
                }
            }
            // What is there to read stays, unless it was in the trash: there it may have been deleted for good.
            Err(e) => {
                if self.view.as_ref().is_none_or(|v| v.deleted) {
                    (self.view, self.problem) = (None, Some(e.to_string().into()));
                }
            }
        }
        cx.notify();
    }

    /// Opens the book where the person was.
    fn begin(&mut self, at: Option<LessonRef>, cx: &mut Context<Self>) {
        let place = Workspace::global(cx).and_then(|ws| ws.update(cx, |ws, _| ws.take_place(self.tab)));
        let Some(at) = at else {
            self.page = Some(Page::Front);
            return;
        };
        self.page = Some(Page::Chapter(at.chapter));
        match place {
            Some((_, scrolled)) if scrolled > 0. => self.scroll.set_offset(point(Pixels::ZERO, px(-scrolled))),
            _ => self.to_idea = at.idea,
        }
    }

    /// How far down one is, as if everything were drawn in its normal size.
    pub(super) fn scrolled(&self) -> f32 {
        -f32::from(self.scroll.offset().y) / cb_ui_kit::theme::scale()
    }

    /// What the book is called.
    pub fn title(&self) -> Option<SharedString> {
        self.view.as_ref().map(|v| v.course.title.clone().into())
    }

    /// Its pages in their order.
    pub fn pages(&self) -> Vec<Page> {
        let Some(v) = &self.view else { return Vec::new() };
        let chapters = v.course.chapters.iter().map(|c| Page::Chapter(c.id.clone()));
        let gone = self.gone().next().map(|_| Page::Gone);
        [Page::Front].into_iter().chain(chapters).chain(gone).collect()
    }

    /// The lines of the list of chapters.
    fn rows(&self) -> Vec<Row> {
        let mut part = None;
        let row = |page: Page| {
            let chapter = match &page {
                Page::Chapter(id) => self.view.as_ref().and_then(|v| Some((v, v.course.chapter(id)?))),
                _ => None,
            };
            let its_part = chapter.and_then(|(_, chapter)| chapter.part.clone());
            let begins = its_part != part;
            part.clone_from(&its_part);
            Row {
                name: self.name_of(&page),
                here: Some(&page) == self.page.as_ref(),
                finished: chapter.is_some_and(|(v, chapter)| v.is_finished(chapter)),
                part: its_part.filter(|_| begins).map(SharedString::from),
                page,
            }
        };
        self.pages().into_iter().map(row).collect()
    }

    /// What was made from something the lessons don't have any more.
    pub(super) fn gone(&self) -> impl Iterator<Item = (usize, &LessonWork)> {
        let all = self.view.iter().flat_map(|v| v.yours.iter().enumerate().map(move |(ix, w)| (v, ix, w)));
        all.filter(|(v, _, w)| v.course.find(&w.at).is_none()).map(|(_, ix, w)| (ix, w))
    }

    pub(super) fn call(&self, v: &CourseView) -> &'static Call {
        if v.course.is_in_steps() { &COURSE } else { &BOOK }
    }

    fn name_of(&self, page: &Page) -> SharedString {
        match page {
            Page::Front => self.view.as_ref().map_or(&BOOK, |v| self.call(v)).about.into(),
            Page::Gone => "No longer in the lessons".into(),
            Page::Chapter(id) => {
                let chapter = self.view.as_ref().and_then(|v| v.course.chapter(id));
                chapter.map(|c| c.title.clone()).unwrap_or_default().into()
            }
        }
    }

    /// Opens a chapter, at an idea in it if one is named.
    pub fn go(&mut self, at: LessonRef, window: &mut Window, cx: &mut Context<Self>) {
        if self.view.is_none() {
            self.wanted = Some(at);
            return;
        }
        if !self.turn_to(&at, cx) {
            say(window, cx, "That chapter is no longer in the lessons");
        }
    }

    /// Whether there was something to turn to.
    fn turn_to(&mut self, at: &LessonRef, cx: &mut Context<Self>) -> bool {
        let Some(v) = &self.view else { return false };
        let chapter = LessonRef { idea: None, ..at.clone() };
        let (page, at) = if v.course.find(at).is_some() {
            (Page::Chapter(at.chapter.clone()), at.clone())
        } else if v.course.find(&chapter).is_some() {
            (Page::Chapter(at.chapter.clone()), chapter)
        } else if self.gone().next().is_some() {
            (Page::Gone, chapter)
        } else {
            if self.page.is_none() {
                self.begin(v.at.clone(), cx);
            }
            return false;
        };
        self.set_page(page, at.idea.clone(), cx);
        true
    }

    fn set_page(&mut self, page: Page, idea: Option<String>, cx: &mut Context<Self>) {
        if let Page::Chapter(chapter) = &page {
            let at = LessonRef { course: self.id, chapter: chapter.clone(), idea: idea.clone() };
            let left = cb_ui_kit::core(cx).leave_off(at);
            cx.spawn(async move |_, _| left.await.ok()).detach();
        }
        self.page = Some(page);
        (self.chosen, self.list_to_page) = (None, true);
        self.scroll.set_offset(point(Pixels::ZERO, Pixels::ZERO));
        self.to_idea = idea;
        cx.notify();
    }

    /// Opens a page from its beginning. The keyboard goes to it, to scroll.
    pub fn open(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.set_page(page, None, cx);
        window.focus(&self.focus, cx);
    }

    /// The page after this one, or before it.
    pub(super) fn beside(&self, forward: bool) -> Option<Page> {
        let pages = self.pages();
        let here = pages.iter().position(|p| Some(p) == self.page.as_ref())?;
        let there = if forward { here + 1 } else { here.checked_sub(1)? };
        pages.get(there).cloned()
    }

    fn step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.beside(forward) {
            self.open(page, window, cx);
        }
    }

    /// The idea in the chapter that is shown, with the names it has now.
    pub fn place(&self, idea: &str) -> Option<LessonPlace> {
        let Some(Page::Chapter(chapter)) = &self.page else { return None };
        let at = LessonRef { course: self.id, chapter: chapter.clone(), idea: Some(idea.into()) };
        place_of(&self.view.as_ref()?.course, &at)
    }

    /// The book as the source of a note. A year such as "c. 350 BC" is left out: it is none a citation could use.
    pub fn source(&self) -> Option<NoteSource> {
        let course = &self.view.as_ref()?.course;
        let year = course.year.as_deref().and_then(|y| y.trim().parse().ok());
        Some(NoteSource { author: Some(course.author.clone()), work: course.work.clone(), year })
    }

    /// The book's page on the web, if there is one that may be offered.
    pub(super) fn link(&self) -> Option<OwnAddress> {
        let link = self.view.as_ref()?.course.link.as_deref()?;
        own_address(link).filter(|a| a.trusted || a.url.starts_with("https://"))
    }

    /// Whether a part of the page is unfolded, by its name: "chapter/idea/looks-for".
    pub fn is_unfolded(&self, key: &str) -> bool {
        self.unfolded.contains(key)
    }

    /// Unfolds a part of the page, or folds it again.
    pub fn fold(&mut self, key: &str, cx: &mut Context<Self>) {
        if !self.unfolded.remove(key) {
            self.unfolded.insert(key.to_owned());
        }
        cx.notify();
    }

    /// Does something to the lessons and says what came of it.
    fn change(&self, changed: cb_api::Pending<()>, done: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |_, cx| {
            let changed = changed.await;
            cx.update(|window, cx| match changed {
                Ok(()) => say(window, cx, done),
                Err(e) => fail(&e, window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// The lessons from before the last update, or the newer ones again.
    pub fn back_to_before(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let changed = cb_ui_kit::core(cx).lessons_before(self.id);
        self.change(changed, "The lessons from before are back", window, cx);
    }

    /// Into the trash. The page says so, and offers to bring them back.
    pub fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let changed = cb_ui_kit::core(cx).remove_lessons(self.id);
        self.change(changed, "Lessons moved to the trash", window, cx);
    }

    pub fn bring_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let back = cb_ui_kit::core(cx).restore_from_trash(TrashRef::Lessons(self.id));
        self.change(back, "The lessons are back", window, cx);
    }

    /// Asks where to, and writes the file there as it was added.
    pub fn save_copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(title) = self.title() else { return };
        let id = self.id;
        // Windows suggests the folder that was used last. The one for essays would list it as an essay.
        let asked = cx.prompt_for_new_path(Path::new(""), Some(&format!("{}.md", file_stem_for(&title))));
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(dest))) = asked.await else { return };
            let Ok(saved) = cx.update(|_, cx| cb_ui_kit::core(cx).save_lessons_copy(id, dest)) else { return };
            let saved = saved.await;
            cx.update(|window, cx| match saved {
                Ok(()) => say(window, cx, "Copy saved"),
                Err(e) => fail(&e, window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Reading with the keyboard, while it is on the page itself.
    fn key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &ev.keystroke.modifiers;
        if !self.focus.is_focused(window) || keys.control || keys.alt || keys.platform {
            return;
        }
        let page = self.scroll.bounds().size.height * 0.9;
        let by = match ev.keystroke.key.as_str() {
            "down" => px(60.),
            "up" => -px(60.),
            "space" if keys.shift => -page,
            "pagedown" | "space" => page,
            "pageup" => -page,
            "home" => -self.scroll.max_offset().y - page,
            "end" => self.scroll.max_offset().y + page,
            _ => return,
        };
        let to = (self.scroll.offset().y - by).clamp(-self.scroll.max_offset().y, Pixels::ZERO);
        self.scroll.set_offset(point(Pixels::ZERO, to));
        cx.stop_propagation();
        cx.notify();
    }

    fn render_header(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let title = self.title().unwrap_or_default();
        let where_it_is = div()
            .flex_1()
            .min_w_0()
            .mr(px(12.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .child(
                shell::pressable(div().id("all-lessons"), Role::Link, "Lessons, all books")
                    .flex_none()
                    // The word stands where the one over the page beside it does.
                    .ml(px(-4.))
                    .px(px(4.))
                    .py(px(3.))
                    .rounded(px(5.))
                    .hover(|s| s.bg(c(colors::HOVER)))
                    .child("Lessons")
                    .on_click(|_, window, cx| {
                        with_workspace(window, cx, |ws, window, cx| ws.open(Screen::Lessons { id: None }, window, cx))
                    }),
            )
            .child("›")
            .child(div().px(px(4.)).min_w_0().truncate().text_color(c(colors::TEXT)).child(title));
        let there = self.view.as_ref().filter(|v| !v.deleted);
        let me = cx.entity().downgrade();
        let chapters = there.filter(|_| narrow).map(|v| {
            let (rows, me) = (self.rows(), me.clone());
            Button::new("lesson-chapters").label(self.call(v).all).small().ghost().dropdown_menu(move |menu, _, _| {
                let menu = if rows.len() > LONG { menu.max_h(px(460.)).scrollable(true) } else { menu };
                rows.iter().fold(menu.max_w(px(420.)), |menu, row| {
                    let (me, page) = (me.clone(), row.page.clone());
                    let menu = row.part.iter().fold(menu, |menu, part| menu.item(PopupMenuItem::label(part.clone())));
                    // The menu scrolls to the one with the tick as it opens.
                    menu.item(PopupMenuItem::new(row.says()).checked(row.here).on_click(move |_, window, cx| {
                        me.update(cx, |this, cx| this.open(page.clone(), window, cx)).ok();
                    }))
                })
            })
        });
        let more = there.map(|v| {
            let (link, before, id, page) = (self.link(), v.can_go_back, self.id, self.call(v).page);
            Button::new("lessons-more").icon(IconName::Ellipsis).tooltip("More actions").small().ghost().dropdown_menu(
                move |menu: PopupMenu, _, _| {
                    let item = |label: &'static str, f: fn(&mut Self, &mut Window, &mut Context<Self>)| {
                        let me = me.clone();
                        PopupMenuItem::new(label).on_click(move |_, window, cx| {
                            me.update(cx, |this, cx| f(this, window, cx)).ok();
                        })
                    };
                    let link = link.clone().map(|link| {
                        PopupMenuItem::new(page)
                            .on_click(move |_, window, cx| crate::source::open(&link, window, cx))
                    });
                    let update = PopupMenuItem::new("Update from a file…")
                        .on_click(move |_, window, cx| update_from_file(id, window, cx));
                    let before = before.then(|| item("Go back to the lessons before", Self::back_to_before));
                    let rest = [item("Save a copy…", Self::save_copy), item("Remove", Self::remove)];
                    link.into_iter().chain([update]).chain(before).chain(rest).fold(menu, PopupMenu::item)
                },
            )
        });
        shell::page_header(where_it_is, div().flex().flex_row().items_center().children(chapters).children(more))
            .into_any_element()
    }

    fn render_chapters(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut here_at = None;
        for (ix, row) in self.rows().into_iter().enumerate() {
            let says = row.says();
            let Row { page, name, here, finished, part } = row;
            let quiet = matches!(page, Page::Gone);
            rows.extend(part.map(|part| {
                shell::muted(part.clone())
                    .id(("lesson-part", ix))
                    .role(Role::Heading)
                    .aria_level(2)
                    .aria_label(part)
                    .px(px(10.))
                    .pt(px(14.))
                    .pb(px(4.))
                    .text_size(px(12.))
                    .into_any_element()
            }));
            let tick = finished.then(|| div().pt(px(3.)).child(shell::icon(IconName::Check, 13., colors::TEXT_MUTED)));
            let row = shell::pressable(div().id(("lesson-chapter", ix)), Role::Button, says)
                .aria_selected(here)
                .px(px(10.))
                .py(px(6.))
                .flex()
                .flex_row()
                .gap(px(6.))
                .rounded(px(6.))
                .line_height(px(19.))
                .text_color(c(match (here, quiet) {
                    (true, _) => colors::TEXT_STRONG,
                    (false, true) => colors::TEXT_MUTED,
                    (false, false) => colors::TEXT_NAV,
                }))
                .hover(|s| s.bg(c(colors::HOVER)))
                .child(div().flex_1().min_w_0().child(name))
                .children(tick)
                .on_click(cx.listener(move |this, _, window, cx| this.open(page.clone(), window, cx)));
            let row = if here { row.bg(c(colors::HOVER)).font_weight(FontWeight::MEDIUM) } else { row };
            if here {
                here_at = Some(rows.len());
            }
            let row = div().id(("lesson-chapter-row", ix)).role(Role::ListItem).pb(px(2.)).child(row);
            rows.push(row.into_any_element());
        }
        if std::mem::take(&mut self.list_to_page)
            && let Some(at) = here_at
        {
            self.list.scroll_to_item(at);
        }
        let all = self.view.as_ref().map_or(&BOOK, |v| self.call(v)).all;
        cb_ui_kit::scrolls(
            div()
                .id("lesson-chapters-list")
                .role(Role::List)
                .aria_label(all)
                .w(px(220.))
                .flex_none()
                .h_full()
                .px(px(10.))
                .py(px(16.))
                .border_r_1()
                .border_color(c(colors::BORDER))
                .on_key_down(|ev: &KeyDownEvent, window, cx| {
                    match (ev.keystroke.modifiers.modified(), ev.keystroke.key.as_str()) {
                        (false, "down") => window.focus_next(cx),
                        (false, "up") => window.focus_prev(cx),
                        _ => return,
                    }
                    cx.stop_propagation();
                })
                .children(rows),
        )
        .tracked(&self.list)
    }

    fn render_page(&mut self, wide: f32, cx: &mut Context<Self>) -> AnyElement {
        let (Some(v), Some(page)) = (&self.view, &self.page) else { return div().into_any_element() };
        let look = Type::now(wide, cx);
        let parts = match page {
            Page::Front => self.render_front(v, &look, cx),
            Page::Gone => self.render_gone(&look),
            Page::Chapter(id) => match v.course.chapter(id) {
                Some(chapter) => {
                    // The ideas come after the chapter's own words.
                    let idea = self.to_idea.as_ref().and_then(|idea| chapter.ideas.iter().position(|i| i.id == *idea));
                    if let Some(ix) = idea {
                        self.scroll.scroll_to_top_of_item(1 + ix);
                    }
                    self.render_chapter(v, chapter, &look, cx)
                }
                None => Vec::new(),
            },
        };
        self.to_idea = None;
        let page = div()
            .id("lesson-page")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(parts)
            .context_menu(|menu, window, cx| {
                // A click in the menu ends the selection.
                let selected = TextSelection::selected_text(window, cx).trim().to_owned();
                menu.item(PopupMenuItem::new("Copy").disabled(selected.is_empty()).on_click(move |_, _, cx: &mut App| {
                    cx.write_to_clipboard(ClipboardItem::new_string(selected.clone()));
                }))
            });
        // What Tab reaches further down is scrolled into sight.
        let seen = Scrollbar::bind_scroll_parent(div().size_full(), Rc::new(self.scroll.clone()), ScrollbarAxis::Vertical);
        cb_ui_kit::around("lesson", &self.scroll, seen.child(page)).into_any_element()
    }
}

impl Render for BookPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let wide = crate::page_width(self.tab, window, cx);
        let narrow = wide < NARROW;
        let body = match (&self.view, &self.problem) {
            (None, Some(problem)) => alone(problem.clone()).into_any_element(),
            (None, None) => div().into_any_element(), // For a moment.
            (Some(v), _) if v.deleted => {
                let back = Button::new("lessons-back").label("Bring back").small().outline();
                alone("These lessons are in the trash.")
                    .child(back.on_click(cx.listener(|this, _, window, cx| this.bring_back(window, cx))))
                    .into_any_element()
            }
            (Some(_), _) => div()
                .size_full()
                .flex()
                .flex_row()
                .children((!narrow).then(|| self.render_chapters(cx)))
                .child(div().flex_1().min_w_0().h_full().child(self.render_page(wide, cx)))
                .into_any_element(),
        };
        div()
            .size_full()
            .key_context(super::CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &NextChapter, window, cx| this.step(true, window, cx)))
            .on_action(cx.listener(|this, _: &PreviousChapter, window, cx| this.step(false, window, cx)))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| this.key(ev, window, cx)))
            .flex()
            .flex_col()
            .child(self.render_header(narrow, cx))
            .child(div().flex_1().min_h_0().child(body))
    }
}
