//! The slim bar over the pages: the title, the page, the size and the contents, and what opens under it: finding words,
//! and the title and the author.

use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cb_types::BookFile;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_kit::{NameBox, NameBoxDone, shell};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    AnyElement, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Role, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
};

use super::ReaderScreen;

/// How long the typing has to rest before the book is searched.
const TYPED: Duration = Duration::from_millis(200);
/// How often what was found so far is taken over.
const LOOK: Duration = Duration::from_millis(60);

type Hit = (usize, Range<usize>);

/// Finding words in the book.
pub(super) struct Finding {
    input: Entity<InputState>,
    hits: Vec<Hit>,
    /// The one that is shown.
    at: Option<usize>,
    /// Nothing is in the whole book.
    nothing: bool,
    /// The whole book was searched.
    over: bool,
    /// Pages whose words were read in their pictures while the book was being searched: the search may have passed
    /// them already, so they are searched once it is over.
    later: Vec<usize>,
    search: Option<Search>,
    _sub: Subscription,
}

struct Search {
    stop: Arc<AtomicBool>,
    _task: Task<()>,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Finding {
    /// What was found on a page, and whether it is the one that is shown.
    pub(super) fn on_page(&self, page: usize) -> Vec<(Range<usize>, bool)> {
        let here = self.hits.iter().enumerate().filter(|(_, (p, _))| *p == page);
        here.map(|(ix, (_, range))| (range.clone(), self.at == Some(ix))).collect()
    }
}

/// The page number is a text box.
pub(super) struct GoTo {
    input: Entity<NameBox>,
    _sub: Subscription,
}

/// The title and the author are being written.
pub(super) struct Naming {
    title: Entity<InputState>,
    author: Entity<InputState>,
    _subs: Vec<Subscription>,
}

impl ReaderScreen {
    pub fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open() {
            return;
        }
        self.naming = None;
        if self.finding.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in the book"));
            let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => this.search(cx),
                InputEvent::PressEnter { shift, .. } => this.next_found(!*shift, cx),
                _ => {}
            });
            self.finding =
                Some(Finding { input, hits: Vec::new(), at: None, nothing: false, over: false, later: Vec::new(), search: None, _sub: sub });
        }
        if let Some(f) = &self.finding {
            let input = f.input.clone();
            input.update(cx, |i, cx| i.focus(window, cx));
        }
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let Some(f) = &mut self.finding else { return };
        let words = f.input.read(cx).value().trim().to_string();
        (f.hits, f.at, f.nothing, f.over, f.search) = (Vec::new(), None, false, false, None);
        // What was read before this search began is searched by it.
        f.later.clear();
        cx.notify();
        let Some(book) = self.open.as_ref().map(|o| o.book.clone()).filter(|_| !words.is_empty()) else { return };
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPED).await;
            let found: Arc<Mutex<(Vec<Hit>, bool)>> = Arc::default();
            let into = found.clone();
            let searching = cx.background_executor().spawn(async move {
                let put = |hits: Vec<Hit>, over: bool| {
                    let mut found = into.lock().unwrap_or_else(PoisonError::into_inner);
                    found.0.extend(hits);
                    found.1 = over;
                };
                cb_pdf::find(&book, &words, &mut |page, ranges| {
                    put(ranges.into_iter().map(|r| (page, r)).collect(), false);
                    !stopped.load(Ordering::Relaxed)
                });
                put(Vec::new(), true);
            });
            loop {
                cx.background_executor().timer(LOOK).await;
                let (hits, over) = {
                    let mut found = found.lock().unwrap_or_else(PoisonError::into_inner);
                    (std::mem::take(&mut found.0), found.1)
                };
                if this.update(cx, |this, cx| this.found(hits, over, cx)).is_err() || over {
                    break;
                }
            }
            searching.await;
        });
        if let Some(f) = &mut self.finding {
            f.search = Some(Search { stop, _task: task });
        }
    }

    /// More of it was found. The first one from here on is shown.
    fn found(&mut self, hits: Vec<Hit>, over: bool, cx: &mut Context<Self>) {
        let here = self.place().0;
        let Some(f) = &mut self.finding else { return };
        f.hits.extend(hits);
        f.over |= over;
        f.nothing = over && f.hits.is_empty();
        let later = if over { std::mem::take(&mut f.later) } else { Vec::new() };
        if f.at.is_none() {
            let next = f.hits.iter().position(|(page, _)| *page >= here);
            if let Some(ix) = next.or((over && !f.hits.is_empty()).then_some(0)) {
                f.at = Some(ix);
                self.show_found(cx);
            }
        }
        for page in later {
            self.search_page(page, cx);
        }
        cx.notify();
    }

    /// A page's words came (they were read in its picture): what is on it is found too. While the book is still being
    /// searched, once that is over.
    pub(super) fn search_page(&mut self, page: usize, cx: &mut Context<Self>) {
        let Some(book) = self.open.as_ref().map(|o| o.book.clone()) else { return };
        if let Some(f) = self.finding.as_mut().filter(|f| !f.over && f.search.is_some() && !f.later.contains(&page)) {
            return f.later.push(page);
        }
        let Some(f) = self.finding.as_mut().filter(|f| f.over && !f.hits.iter().any(|(p, _)| *p == page)) else { return };
        let found = cb_pdf::find_on(&book, f.input.read(cx).value().trim(), page);
        if found.is_empty() {
            return;
        }
        let at = f.hits.partition_point(|(p, _)| *p < page);
        let many = found.len();
        f.hits.splice(at..at, found.into_iter().map(|r| (page, r)));
        f.nothing = false;
        f.at = match f.at {
            Some(shown) if shown >= at => Some(shown + many),
            Some(shown) => Some(shown),
            None => Some(at),
        };
        if f.at == Some(at) {
            self.show_found(cx);
        }
        cx.notify();
    }

    fn next_found(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(f) = self.finding.as_mut().filter(|f| !f.hits.is_empty()) else { return };
        let many = f.hits.len();
        f.at = Some(match (f.at, forward) {
            (Some(at), true) => (at + 1) % many,
            (Some(at), false) => (at + many - 1) % many,
            (None, _) => 0,
        });
        self.show_found(cx);
        cx.notify();
    }

    /// Scrolls to the one that is shown, if it is not in sight.
    fn show_found(&mut self, cx: &mut Context<Self>) {
        let hit = self.finding.as_ref().and_then(|f| f.hits.get(f.at?).cloned());
        let Some((page, range)) = hit.filter(|(page, _)| *page < self.laid.tops.len()) else { return };
        let boxes = self.text_of(page).boxes(range);
        let Some([_, y0, _, y1]) = boxes.first() else { return self.go_to(page, cx) };
        let (from, to) = (self.laid.tops[page] + y0 * self.laid.k, self.laid.tops[page] + y1 * self.laid.k);
        let (top, high) = (-f32::from(self.scroll.offset().y), f32::from(self.scroll.bounds().size.height));
        if from < top + 20. || to > top + high - 20. {
            self.scroll_to(from - high / 3.);
        }
    }

    /// Turns the page number into a text box.
    pub fn ask_for_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_open() {
            return;
        }
        let now = self.label(self.page_read());
        let input = cx.new(|cx| NameBox::new(&now, "Go to page", window, cx));
        let sub = cx.subscribe_in(&input, window, |this, _, done: &NameBoxDone, window, cx| {
            this.going = None;
            if let Some(wanted) = &done.name {
                this.go_to_label(wanted, window, cx);
            }
            if done.by_key {
                window.focus(&this.focus, cx);
            }
            cx.notify();
        });
        self.going = Some(GoTo { input, _sub: sub });
        cx.notify();
    }

    /// The page with this number on it, or else the one so many pages from the first.
    pub fn go_to_label(&mut self, wanted: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(open) = &self.open else { return };
        let wanted = wanted.trim();
        let printed = open.labels.iter().position(|l| l.eq_ignore_ascii_case(wanted));
        let counted = || wanted.parse::<usize>().ok().filter(|n| (1..=open.labels.len()).contains(n)).map(|n| n - 1);
        match printed.or_else(counted) {
            Some(page) => self.go_to(page, cx),
            None => crate::set_status(window, cx, "There is no such page"),
        }
    }

    pub fn ask_for_names(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = &self.row else { return };
        let (title, author) = (row.title.clone().unwrap_or_default(), row.author.clone().unwrap_or_default());
        self.finding = None;
        let mut field = |hint: &'static str, text: String| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(text));
            let sub = cx.subscribe_in(&input, window, |this: &mut Self, _, ev: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = ev {
                    this.keep_names(window, cx);
                }
            });
            (input, sub)
        };
        let ((title, a), (author, b)) = (field("Title", title), field("Author", author));
        let first = title.clone();
        self.naming = Some(Naming { title, author, _subs: vec![a, b] });
        // Later, because the menu this was chosen from first gives the keyboard back to where it was.
        cx.defer_in(window, move |_, window, cx| first.update(cx, |i, cx| i.focus(window, cx)));
        cx.notify();
    }

    fn keep_names(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(n) = self.naming.take() else { return };
        let (title, author) = (n.title.read(cx).value().to_string(), n.author.read(cx).value().to_string());
        self.name(Some(title), Some(author), window, cx);
        window.focus(&self.focus, cx);
    }

    pub(super) fn render_bar(&self, cx: &mut Context<Self>) -> Div {
        let title = self.row.as_ref().map(BookFile::name).unwrap_or_default();
        let bar = div()
            .flex_none()
            .h(px(40.))
            .pl(px(16.))
            .pr(px(8.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.))
            .border_b_1()
            .border_color(c(colors::BORDER))
            .text_size(px(13.))
            .text_color(c(colors::TEXT_NAV))
            .child(div().flex_1().min_w_0().mr(px(8.)).truncate().text_color(c(colors::TEXT)).child(title));
        let Some(open) = self.open.as_ref().filter(|_| self.problem.is_none()) else { return bar };
        let me = cx.entity().downgrade();
        let page = self.page_read();
        let contents = (!open.contents.is_empty()).then(|| {
            let (rows, me) = (open.contents.clone(), me.clone());
            let here = rows.iter().rposition(|(_, _, at)| *at <= page);
            Button::new("book-contents").icon(IconName::List).tooltip("Contents").small().ghost().dropdown_menu(
                move |menu, _, _| {
                    let menu = menu.max_w(px(420.)).max_h(px(480.)).scrollable(true);
                    rows.iter().enumerate().fold(menu, |menu, (ix, (depth, name, page))| {
                        let (me, page) = (me.clone(), *page);
                        let name = format!("{}{name}", "\u{2003}".repeat(usize::from(*depth).min(4)));
                        menu.item(PopupMenuItem::new(name).checked(Some(ix) == here).on_click(move |_, _, cx| {
                            me.update(cx, |this, cx| this.go_to(page, cx)).ok();
                        }))
                    })
                },
            )
        });
        let number = match &self.going {
            Some(g) => div().w(px(64.)).flex().child(g.input.clone()).into_any_element(),
            None => {
                let label = self.label(page);
                shell::pressable(div().id("book-page-number"), Role::Button, format!("Page {label}, go to another"))
                    .px(px(7.))
                    .py(px(3.))
                    .rounded(px(5.))
                    .hover(|s| s.bg(c(colors::HOVER)))
                    .child(SharedString::from(label))
                    .on_click(cx.listener(|this, _, window, cx| this.ask_for_page(window, cx)))
                    .into_any_element()
            }
        };
        let icon = |id: &'static str, glyph: IconName, name: &'static str| shell::icon_button(id, glyph, 26., colors::TEXT_NAV, name);
        let more = Button::new("book-more").icon(IconName::Ellipsis).tooltip("More actions").small().ghost().dropdown_menu(
            move |menu, _, _| {
                let names = me.clone();
                menu.item(PopupMenuItem::new("Title and author…").on_click(move |_, window, cx| {
                    names.update(cx, |this, cx| this.ask_for_names(window, cx)).ok();
                }))
            },
        );
        bar.children(contents)
            .child(number)
            .child(icon("zoom-out", IconName::Minus, "Smaller").on_click(cx.listener(|this, _, _, cx| this.zoom_by(false, cx))))
            .child(icon("fit-width", IconName::MoveHorizontal, "Fit width").on_click(cx.listener(|this, _, _, cx| this.fit_width(cx))))
            .child(icon("zoom-in", IconName::Plus, "Larger").on_click(cx.listener(|this, _, _, cx| this.zoom_by(true, cx))))
            .child(icon("find-in-book", IconName::Search, "Find").on_click(cx.listener(|this, _, window, cx| this.find(window, cx))))
            .child(more)
    }

    /// The line under the bar that something is typed in.
    fn line() -> Div {
        div()
            .flex_none()
            .px(px(16.))
            .py(px(6.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .border_b_1()
            .border_color(c(colors::BORDER))
    }

    pub(super) fn render_finding(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.finding.as_ref()?;
        let button = |id: &'static str, glyph: IconName, name: &'static str| shell::icon_button(id, glyph, 26., colors::TEXT_NAV, name);
        let nothing = f.nothing.then(|| div().id("nothing-found").role(Role::Status).aria_label("Nothing found").child(shell::muted("Nothing found.")));
        let line = Self::line()
            .child(div().flex_1().min_w_0().max_w(px(360.)).child(Input::new(&f.input).small().aria_label("Find in the book")))
            .child(button("found-before", IconName::ChevronUp, "Previous").on_click(cx.listener(|this, _, _, cx| this.next_found(false, cx))))
            .child(button("found-after", IconName::ChevronDown, "Next").on_click(cx.listener(|this, _, _, cx| this.next_found(true, cx))))
            .children(nothing)
            .child(div().flex_1())
            .child(button("stop-finding", IconName::X, "Close").on_click(cx.listener(|this, _, window, cx| {
                this.finding = None;
                window.focus(&this.focus, cx);
                cx.notify();
            })));
        Some(line.into_any_element())
    }

    pub(super) fn render_naming(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.naming.as_ref()?;
        let field = |input: &Entity<InputState>, name: &'static str| {
            div().flex_1().min_w_0().child(Input::new(input).small().aria_label(name))
        };
        let line = Self::line()
            .child(field(&n.title, "Title of the book"))
            .child(field(&n.author, "Author of the book"))
            .child(Button::new("keep-names").label("Keep").small().outline().on_click(cx.listener(|this, _, window, cx| this.keep_names(window, cx))));
        Some(line.into_any_element())
    }
}
