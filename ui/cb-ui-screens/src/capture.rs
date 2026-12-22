//! Capture a thought (studio-ui.md §4.4): a multi-line field, kind and context chips; Ctrl+Enter
//! keeps it in the Common Book (retry reuses the id).
//!
//! The box grows with the text, and a window of its own grows with the box; only a text that doesn't fit on the page
//! or the screen scrolls.
//!
//! Closing the box keeps what was typed: the next one, also after a restart, starts with it. There is one box at a
//! time, over the page or in a window of its own (`anywhere`): opening one takes over what is in the other.
//!
//! Text that is selected in another program comes into an empty box as a quotation with its source ([`Passage`]). Nobody
//! typed it, so closing the box without adding anything leaves nothing behind.

use std::cell::Cell;
use std::rc::Rc;

use cb_text::passage::{Selected, passage};
use cb_richtext::VideoTime;
use cb_types::{
    Capture, CaptureContext, DraftCapture, EntryId, EntryKind, EntryOrigin, LessonPlace, NoteSource, Passage, Provenance, Timestamp,
    VideoPlace,
};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Selectable as _, Sizable as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Context, Entity, FocusHandle, Focusable as _, Global,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Render, SharedString, Styled as _, WeakEntity, Window,
    WindowControlArea, div, size,
};

use crate::anywhere::WINDOW_SIZE;
use crate::{Submit, with_workspace};

pub const CONTEXT: &str = "Capture";

/// The kinds a note can be given by hand, after "Automatic".
const KINDS: [EntryKind; 7] = [
    EntryKind::Thought,
    EntryKind::Quote,
    EntryKind::Question,
    EntryKind::Excerpt,
    EntryKind::Observation,
    EntryKind::Insight,
    EntryKind::Reference,
];

/// What the box says as long as nothing is in it.
const WORDS: &str = "A thought, a quote or a question";

/// Over the page, the box has room for so many lines when little is in it.
const ROWS: usize = 4;
/// From the box to the top of the page: the dialog's distance, and its own.
const ABOVE: f32 = 96. + OWN_ABOVE;
const OWN_ABOVE: f32 = 164.;
/// What stays free under the box, on the page or on the screen.
const BELOW: f32 = 24.;
/// The box without its lines: what is around them, the row of buttons and the border.
const AROUND: f32 = PAD_TOP + PAD_BOTTOM + 16. + 48. + 2.;
const PAD_TOP: f32 = 16.;
const PAD_BOTTOM: f32 = 8.;
/// The line that says why a note was not kept.
const ERROR: f32 = 30.;
/// The two lines that say what a note from the lessons is about.
const BELONGS: f32 = 50.;

/// What was typed in the capture box and not kept yet.
#[derive(Default)]
struct Unkept(Option<DraftCapture>);

impl Global for Unkept {}

/// Reads what the last session left in the capture box. Call it once, when the core is set.
pub fn load_unkept(cx: &mut App) {
    let pending = cb_ui_kit::core(cx).load_draft();
    cx.spawn(async move |cx| {
        if let Ok(Some(d)) = pending.await {
            cx.update(|cx| {
                let now = &mut cx.default_global::<Unkept>().0;
                if now.is_none() {
                    *now = Some(d);
                }
            });
        }
    })
    .detach();
}

/// Remembers `draft` for the next capture box and the next start; `None` says that nothing is left of note `id`.
/// What another box left meanwhile stays.
fn leave_unkept(id: EntryId, draft: Option<DraftCapture>, cx: &mut App) {
    let now = &mut cx.default_global::<Unkept>().0;
    let new = match draft {
        Some(d) => Some(with_other(now.as_ref(), d)),
        None if now.as_ref().is_some_and(|d| d.pending_id == Some(id)) => None,
        None => return,
    };
    now.clone_from(&new);
    // The core writes it whether or not anyone waits for the answer.
    drop(cb_ui_kit::core(cx).save_draft(new));
}

/// `draft`, after the text of another note that is waiting to be kept. The two become one note with an id of its own:
/// either of them may have been kept after all.
fn with_other(waiting: Option<&DraftCapture>, mut draft: DraftCapture) -> DraftCapture {
    if let Some(other) = waiting.filter(|d| d.pending_id != draft.pending_id && !d.text.trim().is_empty()) {
        draft.text = format!("{}\n\n{}", other.text.trim_end(), draft.text);
        draft.private |= other.private;
        draft.source = draft.source.or_else(|| other.source.clone());
        draft.passage = draft.passage.or_else(|| other.passage.clone());
        draft.lesson = draft.lesson.or_else(|| other.lesson.clone());
        draft.video = draft.video.or_else(|| other.video.clone());
        draft.pending_id = Some(EntryId::new());
    }
    draft
}

/// The box that is open, and its window.
#[derive(Default)]
struct OpenBox(Option<(WeakEntity<CaptureOverlay>, AnyWindowHandle)>);

impl Global for OpenBox {}

/// What the next box is to be about.
#[derive(Default)]
struct About {
    /// A reading, or the book of the lessons.
    source: Option<NoteSource>,
    /// The chapter of the lessons, or the idea in it.
    lesson: Option<LessonPlace>,
    /// Stands in the box as long as nothing is written.
    question: Option<String>,
    /// Begun from the page of a video: where that is, if it says. Else the video that is watched is asked.
    video: Option<Option<VideoTime>>,
}

impl Global for About {}

/// Opens an empty box for a note about a reading. What waits in the box to be kept goes on waiting.
pub(crate) fn open_about(source: NoteSource, window: &mut Window, cx: &mut App) {
    open_with(About { source: Some(source), ..About::default() }, window, cx);
}

/// The same for a note about what a video says at `time`. Another one may be playing beside it.
pub(crate) fn open_about_video(source: NoteSource, time: Option<VideoTime>, window: &mut Window, cx: &mut App) {
    open_with(About { source: Some(source), video: Some(time), ..About::default() }, window, cx);
}

/// The same for a note about a chapter or an idea of the lessons for a book.
pub(crate) fn open_about_lesson(
    source: NoteSource,
    lesson: LessonPlace,
    question: Option<String>,
    window: &mut Window,
    cx: &mut App,
) {
    open_with(About { source: Some(source), lesson: Some(lesson), question, video: None }, window, cx);
}

fn open_with(about: About, window: &mut Window, cx: &mut App) {
    cx.set_global(about);
    with_workspace(window, cx, |ws, window, cx| ws.open(cb_ui_kit::Screen::Capture, window, cx));
}

/// Writes what is typed in the open box: the window is closing.
pub(crate) fn save_open(cx: &App) -> Option<cb_api::Pending<()>> {
    cx.try_global::<OpenBox>()?.0.as_ref()?.0.upgrade()?.read(cx).save_text(cx)
}

/// Where a box is.
enum Home {
    /// Over the page.
    Workspace,
    /// In a window of its own, which this closes.
    Window(Rc<dyn Fn(&mut Window, &mut App)>),
}

pub struct CaptureOverlay {
    input: Entity<TextareaState>,
    _subs: Vec<gpui_kit::Subscription>,
    /// Minted once so a retry never duplicates (capture() is idempotent by id).
    id: EntryId,
    busy: bool,
    error: Option<String>,
    pub kind: Option<EntryKind>,
    /// Nothing about it goes online.
    pub private: bool,
    /// Set once the note was kept.
    pub kept: bool,
    /// Another box goes on with the text.
    handed_over: bool,
    /// "from {essay}" when an essay was open.
    pub context: Option<CaptureContext>,
    /// The reading the note is about.
    pub source: Option<NoteSource>,
    /// The chapter or the idea of the lessons it is about.
    pub lesson: Option<LessonPlace>,
    /// Where the video was that was watched when the note was begun.
    pub video: Option<VideoTime>,
    /// The lesson's question, which stands in the box as long as nothing is written.
    question: Option<SharedString>,
    /// What came in from another program. The note is a passage for as long as its words are still there.
    passage: Option<Passage>,
    /// What was selected while something else was in the box.
    pub offered: Option<Passage>,
    home: Home,
    /// The fewest and the most lines the box has room for.
    rows: (usize, usize),
    /// How high the lines were when they were last drawn, and the height the window was last asked to take.
    lines: Rc<Cell<Pixels>>,
    asked: Rc<Cell<Option<Pixels>>>,
}

impl CaptureOverlay {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::at(Home::Workspace, window, cx)
    }

    /// For a window of its own, over another program: `close` closes it.
    pub(crate) fn in_window(close: Rc<dyn Fn(&mut Window, &mut App)>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::at(Home::Window(close), window, cx)
    }

    fn at(home: Home, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let About { source, lesson, question, video } = std::mem::take(cx.default_global::<About>());
        let says = if question.is_some() { "" } else { WORDS };
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(ROWS, ROWS).placeholder(says));
        let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { secondary: true, .. } => this.submit(window, cx),
            // "Clear" is there only with something to clear.
            InputEvent::Change => cx.notify(),
            _ => {}
        });
        // A note about a reading is about that, not about the essay that happens to be open.
        let in_essay = matches!(home, Home::Workspace) && source.is_none();
        let essay = if in_essay { crate::essay::last_essay(cx) } else { None };
        let context = essay.and_then(|e| {
            let e = e.read(cx);
            e.doc.as_ref().map(|d| CaptureContext { doc: d.id, paragraph: 0, doc_title: d.title.clone() })
        });
        cb_ui_kit::core(cx).prewarm(cb_types::ModelRole::Fast);
        let mut this = CaptureOverlay {
            input,
            _subs: vec![sub],
            id: EntryId::new(),
            busy: false,
            error: None,
            kind: None,
            private: false,
            kept: false,
            handed_over: false,
            context,
            source,
            lesson,
            video: None,
            question: question.map(SharedString::from),
            passage: None,
            offered: None,
            home,
            rows: (ROWS, ROWS),
            lines: Rc::default(),
            asked: Rc::default(),
        };
        let other = cx.default_global::<OpenBox>().0.take().and_then(|(other, at)| Some((other.upgrade()?, at)));
        let unkept = match &other {
            Some((other, _)) if !other.read(cx).busy && !other.read(cx).kept => Some(other.update(cx, |o, cx| {
                o.handed_over = true;
                o.as_draft(cx)
            })),
            // The text of a box that is being kept is on its way to the Common Book. What waits is another note.
            _ => {
                let waiting = &mut cx.default_global::<Unkept>().0;
                if let Some(d) = waiting {
                    d.pending_id.get_or_insert(this.id);
                }
                waiting.clone()
            }
        };
        if let Some((other, at)) = other {
            cx.defer(move |cx| {
                at.update(cx, |_, window, cx| other.read(cx).closer(&other)(window, cx)).ok();
            });
        }
        cx.default_global::<OpenBox>().0 = Some((cx.weak_entity(), window.window_handle()));
        // A note about a reading is one of its own: what waits is neither about that reading nor lost. Only what was
        // begun about the same idea of the lessons goes on here.
        let same_idea = |d: &DraftCapture| this.lesson.is_some() && d.lesson.as_ref().map(|l| &l.at) == this.lesson.as_ref().map(|l| &l.at);
        let unkept = match unkept.filter(|d| !d.text.trim().is_empty()) {
            Some(d) if this.source.is_some() && !same_idea(&d) => {
                this.id = EntryId::new();
                let waits = cx.default_global::<Unkept>().0.as_ref().is_some_and(|w| w.pending_id == d.pending_id);
                if !waits && let Some(id) = d.pending_id {
                    leave_unkept(id, Some(d), cx);
                }
                None
            }
            unkept => unkept,
        };
        if let Some(d) = unkept {
            this.input.update(cx, |i, cx| {
                let end = d.text.len();
                i.set_value(d.text, window, cx);
                i.set_selected_range(end..end, cx);
            });
            this.kind = d.kind;
            this.private = d.private;
            this.context = d.context;
            this.source = d.source;
            this.lesson = d.lesson;
            this.video = d.video.and_then(|v| VideoTime::read(&v.name, &v.address));
            this.passage = d.passage;
            this.id = d.pending_id.unwrap_or(this.id);
        } else if let Some(time) = video {
            this.video = time;
        } else if matches!(this.home, Home::Workspace) && this.lesson.is_none() {
            // The workspace cannot be asked while it opens the box.
            cx.defer_in(window, |this, _, cx| {
                this.video = crate::video::watched_now(cx);
                cx.notify();
            });
        }
        this._subs.push(cx.on_release(|s, cx| s.keep_text(cx)));
        this
    }

    /// Leaves what is typed for the next capture box. A note on its way to the Common Book is none of that.
    fn keep_text(&self, cx: &mut App) {
        if self.kept || self.busy || self.handed_over {
            return;
        }
        let draft = self.draft(cx);
        leave_unkept(self.id, draft, cx);
    }

    /// What closes this box, if it is still there.
    fn closer(&self, me: &Entity<Self>) -> Rc<dyn Fn(&mut Window, &mut App)> {
        let me = me.entity_id();
        match &self.home {
            Home::Window(close) => Rc::clone(close),
            Home::Workspace => Rc::new(move |window, cx| {
                with_workspace(window, cx, move |ws, window, cx| {
                    if ws.overlay_view().is_some_and(|v| v.entity_id() == me) {
                        ws.close_overlay(window, cx);
                    }
                })
            }),
        }
    }

    /// Writes what is typed: the window is closing with the box open.
    fn save_text(&self, cx: &App) -> Option<cb_api::Pending<()>> {
        let draft = with_other(cx.try_global::<Unkept>().and_then(|u| u.0.as_ref()), self.draft(cx)?);
        (!self.busy).then(|| cb_ui_kit::core(cx).save_draft(Some(draft)))
    }

    /// What the person would miss: nothing, when the box holds only what came in by itself.
    fn draft(&self, cx: &App) -> Option<DraftCapture> {
        Some(self.as_draft(cx)).filter(|d| !d.text.trim().is_empty() && !self.is_only_passage(&d.text))
    }

    fn is_only_passage(&self, text: &str) -> bool {
        self.passage.as_ref().is_some_and(|p| text.trim() == p.text())
    }

    fn as_draft(&self, cx: &App) -> DraftCapture {
        DraftCapture {
            text: self.text(cx),
            kind: self.kind,
            private: self.private,
            context: self.context.clone(),
            pending_id: Some(self.id),
            source: self.source.clone(),
            passage: self.passage.clone(),
            lesson: self.lesson.clone(),
            video: self.video.as_ref().map(place_of),
            updated_at: Timestamp::now(),
        }
    }

    /// Takes what was selected in the other program. It goes into an empty box, with the caret after it for a thought on
    /// it. Where something is typed already that stays as it is, and the passage is only offered.
    pub fn bring_in(&mut self, selected: &Selected, window: &mut Window, cx: &mut Context<Self>) {
        let Some(new) = passage(selected).filter(|_| !self.busy && !self.kept) else { return };
        let text = self.text(cx);
        if text.trim().is_empty() || self.is_only_passage(&text) {
            self.put_passage("", new, window, cx);
        } else if !text.contains(&new.quote) {
            self.offered = Some(new);
            cx.notify();
        }
    }

    /// Adds the passage that was offered below what is there.
    pub fn add_offered(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // What came into the box now would go with it.
        if self.busy {
            return;
        }
        let Some(new) = self.offered.take() else { return };
        let text = self.text(cx);
        let before = match text.trim_end() {
            "" => String::new(),
            typed => format!("{typed}\n\n"),
        };
        self.put_passage(&before, new, window, cx);
    }

    fn put_passage(&mut self, before: &str, new: Passage, window: &mut Window, cx: &mut Context<Self>) {
        self.offered = None;
        self.replace_text(format!("{before}{}\n\n", new.text()), window, cx);
        self.passage = Some(new);
    }

    /// Throws away what is typed. Ctrl+Z brings it back.
    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_text(String::new(), window, cx);
    }

    /// In one step that can be undone, with the caret at the end.
    fn replace_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let end = text.len();
        self.input.update(cx, |i, cx| {
            i.replace_all(text, window, cx);
            i.set_selected_range(end..end, cx);
        });
        let focus = self.focus(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn focus(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }

    /// Room for as many lines as fit between the top of the box and the end of the page or the screen.
    fn fit(&mut self, window: &Window, cx: &mut Context<Self>) {
        let line = window.rem_size() * 1.25;
        let around = px(AROUND) + if self.error.is_some() { px(ERROR) } else { px(0.) };
        let around = around + if self.lesson.is_some() { px(BELONGS) } else { px(0.) };
        let lines = |height: Pixels| ((height - around) / line).max(1.) as usize;
        let (few, room) = match self.home {
            Home::Workspace => (ROWS, window.viewport_size().height - px(ABOVE)),
            Home::Window(_) => {
                let screen = window.display(cx).map(|d| d.visible_bounds().bottom() - window.bounds().top());
                (lines(px(WINDOW_SIZE.1)), screen.unwrap_or_default())
            }
        };
        let rows = (few, lines(room - px(BELOW)).max(few));
        if rows != self.rows {
            self.rows = rows;
            self.input.update(cx, |i, cx| i.set_auto_grow(rows.0, rows.1, cx));
        }
    }

    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    pub fn input(&self) -> &Entity<TextareaState> {
        &self.input
    }

    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |i, cx| i.set_value(text.to_string(), window, cx));
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() || self.busy {
            return;
        }
        self.busy = true;
        let brought = self.passage.as_ref().filter(|p| text.contains(&p.quote));
        let kind_hint = self.kind.map(|k| (k, Provenance::User));
        // The title of a document looks like a name, so the text alone does not tell. Unless they changed that line.
        let title = brought.filter(|p| p.address.is_none() && p.source.as_ref().is_some_and(|s| text.contains(s.as_str())));
        let titled = title.and_then(|p| p.work.clone()).map(|work| NoteSource { author: None, work, year: None });
        // A passage from elsewhere is not from the reading the note is about.
        let about = self.source.clone().filter(|s| brought.is_none_or(|p| is_from(p, s)));
        let source = about.or(titled).or_else(|| brought.filter(|_| self.source.is_some()).and_then(of_passage));
        let capture = Capture {
            id: self.id,
            origin: match (self.lesson.clone(), &self.video) {
                (Some(place), _) => EntryOrigin::Lesson { place },
                (None, Some(video)) => EntryOrigin::Video { at: place_of(video) },
                (None, None) => EntryOrigin::QuickCapture,
            },
            kind_hint: kind_hint.or(brought.map(|_| (EntryKind::Excerpt, Provenance::Heuristic))),
            text,
            author: source.as_ref().and_then(|s| s.author.clone()),
            work: source.as_ref().map(|s| s.work.clone()),
            locator: None,
            user_source: source.as_ref().map(NoteSource::line),
            tags: Vec::new(),
            private: self.private,
            enrich: true,
            context: self.context.clone(),
        };
        let pending = cb_ui_kit::core(cx).capture(capture);
        // Asked to be kept, so also a passage with nothing added to it.
        let (id, draft) = (self.id, Some(self.as_draft(cx)));
        let at = window.window_handle();
        // Not tied to the window: it may be closed by then, and a note that was not kept must not go with it.
        cx.spawn(async move |this, cx| {
            let r = pending.await;
            cx.update(|cx| {
                let open = this.upgrade();
                match r {
                    Ok(e) => {
                        leave_unkept(id, None, cx);
                        tell(format!("Kept as {}", crate::kind_name(e.kind).to_lowercase()), cx);
                        if let Some(open) = open {
                            open.update(cx, |s, _| s.kept = true);
                            at.update(cx, |_, window, cx| open.read(cx).closer(&open)(window, cx)).ok();
                        }
                    }
                    Err(e) => match open {
                        Some(open) => open.update(cx, |s, cx| {
                            s.busy = false;
                            s.error = Some(format!("Not kept yet: {}. Press Ctrl+Enter to try again.", e.title));
                            cx.notify();
                        }),
                        // The box was closed meanwhile.
                        None => {
                            leave_unkept(id, draft, cx);
                            tell(format!("The note was not kept: {}. Press Ctrl+J to try again.", e.title), cx);
                        }
                    },
                }
            });
        })
        .detach();
        cx.notify();
    }
}

fn place_of(time: &VideoTime) -> VideoPlace {
    VideoPlace { name: time.name.clone(), address: time.address() }
}

/// A question in the place of the words an empty box shows. Those would stay on one line, which is too short for it.
fn asks(question: SharedString) -> gpui_kit::Div {
    div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        // As the text in the box.
        .px(gpui_kit::px(10.))
        .py(gpui_kit::px(8.))
        .text_sm()
        .line_height(gpui_kit::rems(1.25))
        .text_color(c(colors::TEXT_MUTED))
        .child(question)
}

/// The book and the idea a note from the lessons is about, under the text.
fn belongs(s: &CaptureOverlay, cx: &mut Context<CaptureOverlay>) -> Option<gpui_kit::Div> {
    let place = s.lesson.as_ref()?;
    let about = place.idea_title.as_ref().unwrap_or(&place.chapter_title);
    // A title with a comma in it is set in italics for `cb_text`, not for a reader.
    let book = s.source.as_ref().map(|source| source.line().replace('*', ""));
    let line = |text: String| shell::muted(text).line_height(px(20.)).truncate();
    let lines = div().flex_1().min_w_0().flex().flex_col().children(book.map(line)).child(line(format!("For: {about}")));
    let off = Button::new("capture-lesson")
        .icon(IconName::X)
        .accessibility_label("Take the book and the idea off this note")
        .tooltip("Leave this off the note")
        .xsmall()
        .ghost()
        .on_click(cx.listener(|s, _, _, cx| {
            (s.source, s.lesson) = (None, None);
            cx.notify();
        }));
    Some(div().pl(px(24.)).pr(px(12.)).pb(px(10.)).flex().flex_row().items_start().gap(px(8.)).child(lines).child(off))
}

/// Whether the page or the document the passage is from is that work, by its title.
fn is_from(p: &Passage, about: &NoteSource) -> bool {
    let (page, work) = (p.work.as_deref().unwrap_or_default().to_lowercase(), about.work.to_lowercase());
    !page.is_empty() && !work.is_empty() && (page.contains(&work) || work.contains(&page))
}

fn of_passage(p: &Passage) -> Option<NoteSource> {
    let work = p.work.clone().or_else(|| p.address.clone())?;
    Some(NoteSource { author: None, work, year: None })
}

/// `text` for a small button.
fn short(text: &str) -> String {
    const MOST: usize = 24;
    match text.char_indices().nth(MOST) {
        Some((end, _)) => format!("{}\u{2026}", text[..end].trim_end()),
        None => text.to_owned(),
    }
}

/// Says it in the status bar of the main window.
fn tell(text: String, cx: &mut App) {
    if let Some(ws) = cb_ui_kit::Workspace::global(cx) {
        ws.update(cx, |ws, cx| ws.set_status(text, cx));
    }
}

impl Render for CaptureOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fit(window, cx);
        let kind = self.kind;
        let kind_label = kind.map_or("Automatic", crate::kind_name);
        let me = cx.entity().downgrade();
        let kind_menu = Button::new("capture-kind")
            .label(kind_label)
            .accessibility_label(format!("Kind of note: {kind_label}"))
            .tooltip("Kind of note")
            .small()
            .ghost()
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                std::iter::once(None).chain(KINDS.map(Some)).fold(menu, |menu, k| {
                    let me = me.clone();
                    menu.item(
                        PopupMenuItem::new(k.map_or("Automatic", crate::kind_name)).checked(k == kind).on_click(
                            move |_, _, cx| {
                                me.update(cx, |s, cx| {
                                    s.kind = k;
                                    cx.notify();
                                })
                                .ok();
                            },
                        ),
                    )
                })
            });
        let own_window = matches!(self.home, Home::Window(_));
        let typed = !self.text(cx).trim().is_empty();
        let stays = self.draft(cx).is_some();
        let close = self.closer(&cx.entity());
        // Room for the X beside the text.
        let typing = div().pl(px(16.)).pr(px(44.)).pt(px(PAD_TOP)).pb(px(PAD_BOTTOM));
        let (frame, typing) = if own_window {
            let (lines, drawn, asked) = (Rc::clone(&self.lines), Rc::clone(&self.lines), Rc::clone(&self.asked));
            let typing = typing.flex_1().min_h_0().overflow_hidden();
            let typing = typing.on_children_prepainted(move |at, _, _| drawn.set(at[0].size.height));
            // The window is as high as what is in it. It is asked once for each height: it may not get it.
            let frame = div().size_full().rounded(gpui_kit::px(8.)).on_children_prepainted(move |at, window, _| {
                let now = window.viewport_size();
                let rest = now.height - at[0].size.height + px(PAD_TOP + PAD_BOTTOM);
                let wanted = (rest + lines.get()).max(px(WINDOW_SIZE.1));
                if (wanted - asked.get().unwrap_or(now.height)).abs() >= gpui_kit::px(1.) {
                    asked.set(Some(wanted));
                    window.resize(size(now.width, wanted));
                }
            });
            (frame, typing)
        } else {
            (div().w(px(688.)).mt(px(OWN_ABOVE)).rounded(px(12.)), typing)
        };
        frame
            .id("capture")
            .key_context(CONTEXT)
            .on_action(cx.listener(|s, _: &Submit, window, cx| s.submit(window, cx)))
            .relative()
            .flex()
            .flex_col()
            .border_1()
            .border_color(c(colors::BORDER))
            .bg(c(colors::POPOVER))
            // In a box of its own: the text would fill a higher one, and the window never get lower again.
            .child(typing.child(
                div()
                    .relative()
                    .child(
                        Textarea::new(&self.input)
                            .readonly(self.busy)
                            .appearance(false)
                            .aria_label(self.question.clone().unwrap_or_else(|| WORDS.into())),
                    )
                    .children(self.question.clone().filter(|_| self.text(cx).is_empty()).map(asks)),
            ))
            .children(belongs(self, cx))
            .children(self.error.clone().map(|e| div().px(px(24.)).pb(px(8.)).text_size(px(12.)).text_color(c(colors::ERROR)).child(e)))
            .child(
                div()
                    .h(px(48.))
                    .px(px(12.))
                    .border_t_1()
                    .border_color(c(colors::BORDER))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .child(kind_menu)
                    .child(
                        Button::new("capture-private")
                            .icon(if self.private { IconName::Lock } else { IconName::LockOpen })
                            .accessibility_label("Private")
                            .tooltip(if self.private {
                                concat!("Private: ", cb_types::app_name!(), " doesn't look online for reading about it")
                            } else {
                                "Don't look online for reading about this note"
                            })
                            .small()
                            .ghost()
                            .selected(self.private)
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.private = !s.private;
                                cx.notify();
                            })),
                    )
                    .children(self.context.as_ref().map(|ctx| {
                        Button::new("capture-context")
                            .icon(IconName::X)
                            .label(format!("from {}", short(&ctx.doc_title)))
                            .tooltip("Don't link this note to the essay")
                            .small()
                            .ghost()
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.context = None;
                                cx.notify();
                            }))
                    }))
                    .children(self.source.as_ref().filter(|_| self.lesson.is_none()).map(|source| {
                        Button::new("capture-source")
                            .icon(IconName::X)
                            .label(format!("about {}", short(&source.work)))
                            .accessibility_label(format!("About {}. Take this off the note", source.work))
                            .tooltip(format!("About {}. Click to leave this off the note.", source.line()))
                            .small()
                            .ghost()
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.source = None;
                                cx.notify();
                            }))
                    }))
                    .children(self.video.as_ref().filter(|_| self.lesson.is_none()).map(|time| {
                        Button::new("capture-video")
                            .icon(IconName::X)
                            .label(format!("at {}", time.label()))
                            .accessibility_label(format!("{}. Take this off the note", time.says()))
                            .tooltip(format!("{}. Click to leave this off the note.", time.says()))
                            .small()
                            .ghost()
                            .on_click(cx.listener(|s, _, _, cx| {
                                s.video = None;
                                cx.notify();
                            }))
                    }))
                    .children(self.offered.as_ref().map(|p| {
                        Button::new("capture-offered")
                            .icon(IconName::TextQuote)
                            .label("Add the selected text")
                            .tooltip(short(&p.quote))
                            .small()
                            .ghost()
                            .on_click(cx.listener(|s, _, window, cx| s.add_offered(window, cx)))
                    }))
                    .child({
                        let space = div().flex_1().h_full();
                        if own_window { space.window_control_area(WindowControlArea::Drag) } else { space }
                    })
                    .children((typed && !self.busy).then(|| {
                        Button::new("capture-clear")
                            .label("Clear")
                            .tooltip("Throw this text away (Ctrl+Z brings it back)")
                            .small()
                            .ghost()
                            .on_click(cx.listener(|s, _, window, cx| s.clear(window, cx)))
                    }))
                    .child(shell::kbd("Ctrl Enter"))
                    .child(
                        Button::new("capture-save")
                            .label(if self.busy { "Keeping…" } else { "Keep" })
                            .small()
                            .primary()
                            .on_click(cx.listener(|s, _, window, cx| s.submit(window, cx))),
                    ),
            )
            .child(
                div().absolute().top(px(10.)).right(px(10.)).child(
                    Button::new("capture-close")
                        .icon(IconName::X)
                        .accessibility_label("Close")
                        .tooltip(if stays { "Close (Esc). Your text stays for next time." } else { "Close (Esc)" })
                        .small()
                        .ghost()
                        .on_click(move |_, window, cx| close(window, cx)),
                ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_that_waits_is_not_overwritten_by_another() {
        let draft = |text: &str, id| DraftCapture {
            text: text.into(),
            kind: None,
            private: false,
            context: None,
            pending_id: Some(id),
            source: None,
            passage: None,
            lesson: None,
            video: None,
            updated_at: Timestamp::now(),
        };
        let (a, b) = (EntryId::new(), EntryId::new());
        let waiting = draft("One", a);
        let same = with_other(Some(&waiting), draft("One more", a));
        assert_eq!((same.text.as_str(), same.pending_id), ("One more", Some(a)));
        let both = with_other(Some(&waiting), draft("Two", b));
        assert_eq!(both.text, "One\n\nTwo");
        assert!(both.pending_id.is_some_and(|id| id != a && id != b));

        // A note that was begun about an idea of the lessons stays one, whichever of the two it was.
        let at = cb_types::LessonRef { course: cb_types::CourseId::new(), chapter: "second".into(), idea: None };
        let (course_title, chapter_title) = ("Descartes".into(), "Second Meditation".into());
        let place = LessonPlace { at, course_title, chapter_title, idea_title: None };
        let about = |text, id| DraftCapture { lesson: Some(place.clone()), ..draft(text, id) };
        assert_eq!(with_other(Some(&about("One", a)), draft("Two", b)).lesson.as_ref(), Some(&place));
        assert_eq!(with_other(Some(&waiting), about("Two", b)).lesson.as_ref(), Some(&place));

        // So does one that was begun while a video was watched.
        let at = VideoPlace { name: "On boredom".into(), address: "https://youtu.be/aqz-KE-bpKQ?t=862".into() };
        let watched = |text, id| DraftCapture { video: Some(at.clone()), ..draft(text, id) };
        assert_eq!(with_other(Some(&watched("One", a)), draft("Two", b)).video.as_ref(), Some(&at));
        assert_eq!(with_other(Some(&waiting), watched("Two", b)).video.as_ref(), Some(&at));
    }
}
