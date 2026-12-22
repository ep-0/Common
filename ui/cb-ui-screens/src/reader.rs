//! A book (a PDF file) that is read beside an essay: its pages one under another, the passages marked in it, and the way
//! a passage becomes a quotation in the essay with its page in a footnote (`words.rs`). The pages are drawn by cb-pdf on
//! a background thread (`pictures.rs`); the slim bar on top is in `bar.rs`.

pub(crate) mod back;
mod bar;
mod epub;
mod pages;
mod pictures;
mod recognised;
mod words;

use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use cb_pdf::{Book, PageText, PdfError};
use cb_types::{BookFile, BookId, BookMark, BookMarkId};
use cb_ui_kit::theme::px;
use cb_ui_kit::{PageCommand, Screen, Workspace, shell};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::Button;
use gpui_kit::{
    AnyElement, AnyView, App, Context, FocusHandle, InteractiveElement as _, IntoElement, KeyBinding, KeyDownEvent,
    ParentElement as _, PathPromptOptions, Render, Role, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, actions,
    div, point,
};

use self::bar::{Finding, GoTo, Naming};
use self::pages::Laid;
use self::pictures::Pictures;
pub use self::recognised::keep_read_pages_in;
use self::recognised::Reading;
use crate::{page_width, set_status, with_workspace};

actions!(
    reader,
    [FindInBook, QuoteInEssay, MarkWords, KeepInBook, DiscussWords, CopyWords, LeaveBar, ZoomIn, ZoomOut, FitWidth, GoToPage, NameTheBook]
);

const CONTEXT: &str = "Reader";
/// Between two pages, and above the first.
const GAP: f32 = 12.;
/// At the sides of a page.
const SIDE: f32 = 16.;
/// A page that fits the window gets no wider than this, at text size 1: longer lines are no easier to read.
const WIDEST: f32 = 1000.;
/// Pixels to a point when the page is as large as it is printed.
const PRINTED: f32 = 96. / 72.;
/// How long one stays at a place before it is kept.
const SETTLED: Duration = Duration::from_secs(1);

pub(crate) fn keymap() -> Vec<KeyBinding> {
    use cb_ui_kit::workspace::{NextControl, PreviousControl};
    let c = Some(CONTEXT);
    vec![
        KeyBinding::new("ctrl-f", FindInBook, c),
        KeyBinding::new("ctrl-enter", QuoteInEssay, c),
        KeyBinding::new("ctrl-c", CopyWords, c),
        KeyBinding::new("escape", LeaveBar, c),
        KeyBinding::new("ctrl-=", ZoomIn, c),
        KeyBinding::new("ctrl-+", ZoomIn, c),
        KeyBinding::new("ctrl--", ZoomOut, c),
        KeyBinding::new("ctrl-0", FitWidth, c),
        KeyBinding::new("ctrl-g", GoToPage, c),
        KeyBinding::new("tab", NextControl, Some("Reader > Input")),
        KeyBinding::new("shift-tab", PreviousControl, Some("Reader > Input")),
    ]
}

pub(crate) fn palette_commands() -> Vec<PageCommand> {
    let about = |screen: &Screen, _: &App| matches!(screen, Screen::Reading { .. });
    vec![
        PageCommand { label: "Find in the book", about, action: Rc::new(FindInBook) },
        PageCommand { label: "Go to a page", about, action: Rc::new(GoToPage) },
        PageCommand { label: "Title and author of the book", about, action: Rc::new(NameTheBook) },
    ]
}

/// Keeps where the open books are: the window is closing.
pub(crate) fn leave_open_books(cx: &App) -> Vec<cb_api::Pending<()>> {
    let Some(ws) = Workspace::global(cx) else { return Vec::new() };
    let books = ws.read(cx).tabs.iter().filter_map(|t| t.view.view.clone().downcast::<ReaderScreen>().ok());
    books.filter_map(|b| b.read(cx).leave(cx)).collect()
}

/// Why there are no pages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Gone,
    Locked,
    Damaged,
    /// An EPUB whose words are locked against copying (DRM).
    Protected,
}

impl Problem {
    pub fn says(self) -> &'static str {
        match self {
            Problem::Gone => "The file is not where it was.",
            Problem::Locked => "This file asks for a password, so it can't be read here.",
            Problem::Damaged => "This file can't be read. It may be damaged.",
            Problem::Protected => "This book is protected against copying, so it can't be read here.",
        }
    }
}

/// A file that was read, with what is asked of it again and again.
struct Opened {
    book: Book,
    /// Of each page, in points.
    sizes: Vec<(f32, f32)>,
    /// The page numbers as printed.
    labels: Vec<String>,
    contents: Vec<(u8, String, usize)>,
    title: Option<String>,
    author: Option<String>,
}

fn read_file(path: &std::path::Path) -> Result<Opened, PdfError> {
    let book = Book::open(path)?;
    let pages = 0..book.pages();
    Ok(Opened {
        sizes: pages.clone().map(|p| book.size(p)).collect(),
        labels: pages.map(|p| book.label(p)).collect(),
        contents: book.contents(),
        title: book.title().filter(|t| is_title(t)),
        author: book.author().filter(|a| !a.trim().is_empty()),
        book,
    })
}

/// Many files only say what program or what file they were made from.
fn is_title(text: &str) -> bool {
    let text = text.trim().to_lowercase();
    let file = [".doc", ".docx", ".pdf", ".indd", ".tex", ".dvi", ".qxd", ".rtf"].iter().any(|e| text.ends_with(e));
    !(text.is_empty() || file || text.starts_with("microsoft word") || text.starts_with("untitled"))
}

/// A place in the text: the page, and where in its text.
type Spot = (usize, usize);

pub struct ReaderScreen {
    pub id: BookId,
    pub focus: FocusHandle,
    pub row: Option<BookFile>,
    pub problem: Option<Problem>,
    open: Option<Opened>,
    laid: Laid,
    pub scroll: ScrollHandle,
    /// Times the printed size; 0 = as wide as the window allows.
    zoom: f32,
    /// Where to go once the pages are laid out: the page, and how much of it is scrolled away.
    wanted: Option<(usize, f32)>,
    /// What was kept of the place and the zoom.
    stored: (u32, f32, f32),
    leaving: Option<Task<()>>,
    texts: HashMap<usize, Arc<PageText>>,
    reading_texts: bool,
    pictures: Pictures,
    /// The words of pages that are only pictures (`recognised.rs`).
    reading: Reading,
    /// From where the mouse was pressed to where it is.
    pub selected: Option<(Spot, Spot)>,
    selecting: bool,
    pub marks: Vec<BookMark>,
    /// The mark that was clicked.
    pub chosen: Option<BookMarkId>,
    /// The one removed last, until something else is clicked.
    removed: Option<BookMark>,
    /// It was said that a page is only a picture.
    said_picture: bool,
    finding: Option<Finding>,
    naming: Option<Naming>,
    going: Option<GoTo>,
    /// A quotation in the essay whose page is to be shown once the pages are there.
    quoted: Option<back::Quoted>,
    /// The book is an EPUB: its text, not pages (`epub.rs`).
    epub: Option<epub::Epub>,
    _subs: Vec<Subscription>,
}

impl ReaderScreen {
    pub fn new(id: BookId, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let core = cb_ui_kit::core(cx);
        let (row, marks) = (core.book(id), core.book_marks(id));
        cx.spawn_in(window, async move |this, cx| {
            let (row, marks) = (row.await, marks.await.unwrap_or_default());
            this.update_in(cx, |this, window, cx| {
                this.marks = marks;
                match row {
                    Ok(row) => this.open_row(row, window, cx),
                    Err(_) => this.problem = Some(Problem::Gone),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        let closed = cx.on_release(|this, cx| {
            for picture in this.pictures.take_all() {
                cx.drop_image(picture, None);
            }
            if let Some(left) = this.leave(cx) {
                cx.spawn(async move |_| left.await.ok()).detach();
            }
        });
        ReaderScreen {
            id,
            focus: cx.focus_handle(),
            row: None,
            problem: None,
            open: None,
            laid: Laid::default(),
            scroll: ScrollHandle::new(),
            zoom: 0.,
            wanted: None,
            stored: (0, 0., 0.),
            leaving: None,
            texts: HashMap::new(),
            reading_texts: false,
            pictures: Pictures::default(),
            reading: Reading::default(),
            selected: None,
            selecting: false,
            marks: Vec::new(),
            chosen: None,
            removed: None,
            said_picture: false,
            finding: None,
            naming: None,
            going: None,
            quoted: None,
            epub: None,
            _subs: vec![closed],
        }
    }

    /// Its pages are there.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    fn open_row(&mut self, row: BookFile, window: &mut Window, cx: &mut Context<Self>) {
        self.stored = (row.page, row.place, row.zoom);
        self.zoom = row.zoom;
        self.wanted = Some((row.page as usize, row.place));
        self.row = Some(row);
        self.show_title(window, cx);
        self.read(window, cx);
    }

    fn read(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.row.as_ref().map(|r| r.path.clone()) else { return };
        if epub::is_epub(&path) {
            return self.read_epub(path, window, cx);
        }
        self.problem = None;
        let reading = cx.background_executor().spawn(async move { read_file(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let read = reading.await;
            this.update_in(cx, |this, window, cx| {
                match read {
                    Ok(opened) if opened.sizes.is_empty() => this.problem = Some(Problem::Damaged),
                    Ok(opened) => this.opened(opened, window, cx),
                    Err(PdfError::NotFound) => this.problem = Some(Problem::Gone),
                    Err(PdfError::Locked) => this.problem = Some(Problem::Locked),
                    Err(PdfError::Damaged(_)) => this.problem = Some(Problem::Damaged),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn opened(&mut self, opened: Opened, window: &mut Window, cx: &mut Context<Self>) {
        let unnamed = self.row.as_ref().is_some_and(|r| r.title.is_none() && r.author.is_none());
        if unnamed && (opened.title.is_some() || opened.author.is_some()) {
            self.name(opened.title.clone(), opened.author.clone(), window, cx);
        }
        // The words of the whole book tell, when words are quoted, whether a line's end divides a word.
        let book = opened.book.clone();
        cx.background_executor().spawn(async move { book.lexicon() }).detach();
        self.open = Some(opened);
        self.laid = Laid::default();
        self.show_quoted_now(cx);
    }

    fn show_title(&self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(title) = self.row.as_ref().map(BookFile::name) else { return };
        let me: AnyView = cx.entity().into();
        with_workspace(window, cx, move |ws, _, cx| ws.set_title_for(&me, title, cx));
    }

    /// What the book is called in the footnotes that cite it, and who wrote it.
    pub fn name(&mut self, title: Option<String>, author: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let there = |s: Option<String>| s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
        let (title, author) = (there(title), there(author));
        let named = cb_ui_kit::core(cx).name_book(self.id, title.clone(), author.clone());
        self.keep(named, "Couldn't keep the title", window, cx);
        if let Some(row) = &mut self.row {
            (row.title, row.author) = (title, author);
        }
        self.show_title(window, cx);
        cx.notify();
    }

    /// Waits until it is stored, and says so if it could not be.
    fn keep(&self, stored: cb_api::Pending<()>, failed: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |_, cx| {
            if let Err(e) = stored.await {
                cx.update(|window, cx| set_status(window, cx, format!("{failed}: {}", e.title))).ok();
            }
        })
        .detach();
    }

    /// Asks where the file is now.
    fn find_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = Some("Find the book".into());
        let chosen = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(files))) = chosen.await else { return };
            let Some(file) = files.into_iter().next() else { return };
            this.update_in(cx, |this, window, cx| this.is_at(file, window, cx)).ok();
        })
        .detach();
    }

    fn is_at(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let found = cb_ui_kit::core(cx).find_book(self.id, path);
        cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            this.update_in(cx, |this, window, cx| match found {
                Ok(row) if row.id == this.id => this.open_row(row, window, cx),
                // It is a book that was opened there before, with marks of its own.
                Ok(row) => with_workspace(window, cx, move |ws, window, cx| {
                    ws.open(Screen::Reading { id: row.id }, window, cx);
                }),
                Err(e) => set_status(window, cx, format!("{}: {}", e.title, e.detail)),
            })
            .ok();
        })
        .detach();
    }

    /// The page at the top of the window, and how much of it is scrolled away.
    pub fn place(&self) -> (usize, f32) {
        if self.laid.tops.is_empty() {
            return self.wanted.unwrap_or((self.stored.0 as usize, self.stored.1));
        }
        let y = GAP - f32::from(self.scroll.offset().y);
        let page = self.laid.page_at(y);
        (page, ((y - self.laid.tops[page]) / self.laid.sizes[page].1).clamp(0., 1.))
    }

    /// The page one is reading: the one a third down the window.
    pub fn page_read(&self) -> usize {
        if self.laid.tops.is_empty() {
            return self.place().0;
        }
        self.laid.page_at(f32::from(self.scroll.bounds().size.height) / 3. - f32::from(self.scroll.offset().y))
    }

    /// Shows a page from its top.
    pub fn go_to(&mut self, page: usize, cx: &mut Context<Self>) {
        self.wanted = Some((page, 0.));
        cx.notify();
    }

    /// Puts this height at the top of the window.
    fn scroll_to(&self, y: f32) {
        let most = (self.laid.height - f32::from(self.scroll.bounds().size.height)).max(0.);
        self.scroll.set_offset(point(self.scroll.offset().x, gpui_kit::px(-y.clamp(0., most))));
    }

    /// Lays the pages out for this much room. What one was reading stays where it is.
    fn lay_out(&mut self, room: f32) {
        let Some(open) = &self.open else { return };
        let scale = cb_ui_kit::theme::scale();
        let widest = open.sizes.iter().map(|s| s.0).fold(1., f32::max);
        let k = match self.zoom {
            z if z > 0. => z * PRINTED * scale,
            _ => ((room - 2. * SIDE).min(WIDEST * scale) / widest).max(0.1),
        };
        if (self.laid.k, self.laid.room) != (k, room) || self.laid.tops.is_empty() {
            let place = self.wanted.take().unwrap_or_else(|| self.place());
            self.laid = Laid::new(k, room, &open.sizes);
            self.wanted = Some(place);
        }
        if let Some((page, gone)) = self.wanted.take() {
            let page = page.min(self.laid.tops.len() - 1);
            let y = self.laid.tops[page] + gone * self.laid.sizes[page].1 - GAP;
            // How high the window is is not known before it was drawn; gpui sees to it that this is not too far.
            self.scroll.set_offset(point(gpui_kit::px(0.), gpui_kit::px(-y.max(0.))));
        }
    }

    fn zoom_by(&mut self, larger: bool, cx: &mut Context<Self>) {
        const STEPS: [f32; 13] = [0.5, 0.67, 0.8, 0.9, 1., 1.1, 1.25, 1.5, 1.75, 2., 2.5, 3., 4.];
        // Times the printed size, as it is now.
        let now = self.laid.k / PRINTED / cb_ui_kit::theme::scale();
        let next = match larger {
            true => STEPS.into_iter().find(|z| *z > now + 0.01),
            false => STEPS.into_iter().rev().find(|z| *z < now - 0.01),
        };
        if let Some(next) = next.filter(|_| self.is_open()) {
            self.zoom = next;
            cx.notify();
        }
    }

    fn fit_width(&mut self, cx: &mut Context<Self>) {
        self.zoom = 0.;
        cx.notify();
    }

    fn left_at(&self) -> (u32, f32, f32) {
        let (page, gone) = self.place();
        (page as u32, gone, self.zoom)
    }

    /// Keeps where one is in the book, if that changed.
    fn leave(&self, cx: &App) -> Option<cb_api::Pending<()>> {
        if self.epub.is_some() {
            return self.leave_epub(cx);
        }
        let (page, place, zoom) = self.left_at();
        let changed = self.is_open() && (page, place, zoom) != self.stored;
        changed.then(|| cb_ui_kit::core(cx).leave_book(self.id, page, place, zoom))
    }

    fn leave_soon(&mut self, cx: &mut Context<Self>) {
        if self.left_at() == self.stored {
            return;
        }
        self.leaving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLED).await;
            let left = this.update(cx, |this, cx| {
                let left = this.leave(cx);
                this.stored = this.left_at();
                left
            });
            if let Ok(Some(left)) = left {
                left.await.ok();
            }
        }));
    }

    /// The text of a page. It is there already if the page was near sight for a moment.
    fn text_of(&mut self, page: usize) -> Arc<PageText> {
        if let Some(text) = self.texts.get(&page) {
            return text.clone();
        }
        let text = self.open.as_ref().map(|o| o.book.text_shared(page)).unwrap_or_default();
        self.texts.insert(page, text.clone());
        text
    }

    /// Reads the text of the pages near sight, and forgets that of pages far away.
    fn read_texts(&mut self, near: std::ops::Range<usize>, cx: &mut Context<Self>) {
        const MOST: usize = 60;
        let Some(open) = self.open.as_ref().filter(|_| !self.reading_texts) else { return };
        let missing: Vec<usize> = near.clone().filter(|p| !self.texts.contains_key(p)).collect();
        if missing.is_empty() {
            return;
        }
        if self.texts.len() > MOST {
            self.texts.retain(|page, _| page.abs_diff(near.start) < MOST / 4);
        }
        self.reading_texts = true;
        let book = open.book.clone();
        let read = cx.background_executor().spawn(async move {
            missing.into_iter().map(|page| (page, book.text_shared(page))).collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                this.reading_texts = false;
                this.texts.extend(read);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn pressed_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let page = self.scroll.bounds().size.height - px(40.);
        let y = -self.scroll.offset().y;
        let to = match e.keystroke.key.as_str() {
            _ if e.keystroke.modifiers.modified() => return,
            "down" => y + px(48.),
            "up" => y - px(48.),
            "pagedown" | "space" => y + page,
            "pageup" => y - page,
            "home" => gpui_kit::px(0.),
            "end" => gpui_kit::px(self.laid.height),
            _ => return,
        };
        self.scroll_to(f32::from(to));
        cx.stop_propagation();
        cx.notify();
    }

    /// Closes what is open in the bar, or lets go of the words.
    fn leave_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let closed = self.finding.take().is_some() | self.naming.take().is_some();
        if closed {
            window.focus(&self.focus, cx);
        } else if !(self.selected.take().is_some() | self.chosen.take().is_some() | self.removed.take().is_some()) {
            return cx.propagate();
        }
        cx.notify();
    }

    fn render_problem(&self, problem: Problem, cx: &mut Context<Self>) -> AnyElement {
        let find = (problem == Problem::Gone && self.row.is_some()).then(|| {
            let button = Button::new("find-book").label("Find it…").small().outline();
            button.on_click(cx.listener(|this, _, window, cx| this.find_file(window, cx)))
        });
        div()
            .id("book-problem")
            .role(Role::Status)
            .aria_label(problem.says())
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .child(shell::muted(problem.says()))
            .children(find)
            .into_any_element()
    }

    /// The number printed on a page.
    fn label(&self, page: usize) -> String {
        self.open.as_ref().and_then(|o| o.labels.get(page).cloned()).unwrap_or_else(|| (page + 1).to_string())
    }
}

impl Render for ReaderScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.epub.is_some() || self.row.as_ref().is_some_and(|r| epub::is_epub(&r.path)) {
            return self.render_epub(window, cx);
        }
        let width = page_width(cx.entity_id(), window, cx);
        let body = match self.problem {
            Some(problem) => self.render_problem(problem, cx),
            None if self.is_open() => self.render_pages(width, window, cx),
            None => div().flex_1().into_any_element(),
        };
        div()
            .id("reader")
            .size_full()
            .flex()
            .flex_col()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, e: &KeyDownEvent, window, cx| {
                // What is typed in a text box stays there.
                if this.focus.is_focused(window) {
                    this.pressed_key(e, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FindInBook, window, cx| this.find(window, cx)))
            .on_action(cx.listener(|this, _: &QuoteInEssay, window, cx| this.quote_in_essay(window, cx)))
            .on_action(cx.listener(|this, _: &MarkWords, window, cx| this.mark_selected(window, cx)))
            .on_action(cx.listener(|this, _: &CopyWords, _, cx| this.copy_words(cx)))
            .on_action(cx.listener(|this, _: &LeaveBar, window, cx| this.leave_bar(window, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_by(true, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_by(false, cx)))
            .on_action(cx.listener(|this, _: &FitWidth, _, cx| this.fit_width(cx)))
            .on_action(cx.listener(|this, _: &GoToPage, window, cx| this.ask_for_page(window, cx)))
            .on_action(cx.listener(|this, _: &NameTheBook, window, cx| this.ask_for_names(window, cx)))
            .child(self.render_bar(cx))
            .children(self.render_finding(cx))
            .children(self.render_naming(cx))
            .child(body)
            .into_any_element()
    }
}
