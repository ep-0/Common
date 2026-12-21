//! The words one selects in a book, and what becomes of them: a quotation in the essay with the page in a footnote, a
//! mark that stays in the book, a note in the Common Book, a dialogue.

use std::ops::Range;

use cb_types::{
    BookFile, BookId, BookMark, BookMarkId, Capture, EntryId, EntryKind, EntryOrigin, NoteSource, Provenance, Seed, Timestamp,
};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{
    AnyElement, App, AsyncWindowContext, ClipboardItem, Context, Entity, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement as _, Pixels, Point, Role, StatefulInteractiveElement as _, Styled as _, Window, div,
};

use super::{ReaderScreen, Spot};
use crate::essay::{EssayScreen, last_essay, start_and_open};
use crate::set_status;

/// A quotation with fewer words goes into the sentence, a longer one gets a paragraph of its own.
const SHORT: usize = 40;
/// About how wide the bar under the words is.
const BAR: f32 = 330.;
/// How many times a footnote is asked for, when what stands before the caret changes while it is being written.
const ASKED: usize = 4;
/// How many pages before and after a page tell, with their words, whether a line of it ends inside a word.
const NEAR: usize = 4;

/// Words of the book, and where they are.
pub(super) struct Passage {
    words: String,
    /// The first and the last page, as printed.
    from: String,
    to: String,
    /// What of each page.
    parts: Vec<(usize, Range<usize>)>,
}

impl Passage {
    /// Where its words begin and end: the page, and the place in the page's text.
    fn ends(&self) -> Option<((usize, usize), (usize, usize))> {
        let (first, last) = (self.parts.first()?, self.parts.last()?);
        Some(((first.0, first.1.start), (last.0, last.1.end)))
    }
}

/// "Aristotle, *Metaphysics*, p. 214."
pub(crate) fn source_of(book: &BookFile, from: &str, to: &str) -> String {
    source_at(book, &pages(from, to))
}

/// "Plato, *Republic* 514a." or "Aristotle, *Metaphysics*, p. 214.": the place is a reference or the pages.
pub(crate) fn source_at(book: &BookFile, place: &str) -> String {
    let author = book.author.as_deref().map(|a| format!("{}, ", escaped(a))).unwrap_or_default();
    let between = if place.starts_with("p") { ", " } else { " " };
    format!("{author}*{}*{between}{}.", escaped(&book.name()), escaped(place))
}

fn pages(from: &str, to: &str) -> String {
    if from == to { format!("p. {from}") } else { format!("pp. {from}\u{2013}{to}") }
}

/// Where the words are, as a footnote says it: the classical reference when the book has one ("514a\u{2013}b"),
/// else the pages as printed.
fn place_of(reference: Option<&str>, from: &str, to: &str) -> String {
    reference.map_or_else(|| pages(from, to), str::to_owned)
}

/// Plain words in Markdown: nothing in them makes them bold, a link or a heading.
pub(super) fn escaped(words: &str) -> String {
    let mut out = String::with_capacity(words.len() + 8);
    for ch in words.chars() {
        if matches!(ch, '\\' | '`' | '*' | '_' | '[' | ']' | '<' | '>' | '|' | '~' | '$') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// A line that begins like a list or a heading stays a line of text.
fn guarded(line: &str) -> String {
    let line = escaped(line.trim());
    if line.starts_with(['-', '+', '#', '=']) {
        return format!("\\{line}");
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    match line.as_bytes().get(digits) {
        Some(b'.' | b')') if digits > 0 => format!("{}\\{}", &line[..digits], &line[digits..]),
        _ => line,
    }
}

/// The words as a quotation with a plain footnote that says where they are from.
pub(crate) fn quotation(words: &str, source: &str) -> String {
    quotation_cited(words, &format!("[^1]\n\n[^1]: {source}"))
}

/// Puts a quotation in the essay at its caret, its footnote citing the book at this place. The footnote is told from
/// what was cited before the caret (a work cited before is cited shorter), so it is asked for with what stands before
/// the caret when the words go in: the writer may type, or move the caret, while it is being written. When that changed
/// meanwhile, it is asked for again. `plain` is the quotation with its source in plain words, for when it can't be cited.
pub(super) async fn insert_cited(
    essay: Entity<EssayScreen>,
    book: BookId,
    place: String,
    words: String,
    plain: String,
    cx: &mut AsyncWindowContext,
) {
    let Ok(core) = cx.update(|_, cx| cb_ui_kit::core(cx)) else { return };
    let labels = |cx: &App| essay.read(cx).editor.read(cx).labels_before_caret();
    for asked in 1..=ASKED {
        let Ok(before) = cx.update(|_, cx| labels(cx)) else { return };
        let cited = core.cite_book(book, place.clone(), before.clone()).await;
        let put = cx.update(|window, cx| {
            if labels(cx) != before && asked < ASKED {
                return false;
            }
            let text = match &cited {
                Ok(footnote) => quotation_cited(&words, footnote),
                Err(_) => plain.clone(),
            };
            let title = essay.read(cx).title();
            essay.update(cx, |e, cx| {
                e.uncover_text(cx);
                e.editor.update(cx, |v, cx| v.insert_at_caret(&text, window, cx));
            });
            set_status(window, cx, format!("Quoted in {title}"));
            true
        });
        if !matches!(put, Ok(false)) {
            return;
        }
    }
}

/// The words as a quotation with the footnote that cites their work: its mark, an empty line, and the note, as the
/// core gives it (`cite_book`).
pub(crate) fn quotation_cited(words: &str, footnote: &str) -> String {
    let words = words.trim();
    let short = words.split_whitespace().count() < SHORT && !words.contains('\n');
    let quoted = if short {
        format!("\u{201c}{}\u{201d}", escaped(words))
    } else {
        words.lines().map(|l| format!("> {}", guarded(l)).trim_end().to_owned()).collect::<Vec<_>>().join("\n")
    };
    format!("{quoted}{footnote}")
}

/// The words of a book and the dictionary of the essays, as they tell a word divided at the end of a line from two: a
/// word the dictionary has is one of its own, and so is a word that stands whole in the book; the word they make
/// together is one where either has it.
struct Known {
    book: Option<std::sync::Arc<cb_pdf::Lexicon>>,
    dictionary: Option<cb_ui_richtext::Dictionary>,
}

impl cb_pdf::Words for Known {
    fn has(&self, word: &str) -> bool {
        self.book.as_ref().is_some_and(|b| b.has(word)) || self.dictionary.as_ref().is_some_and(|d| d.knows(word))
    }

    fn has_inline(&self, word: &str) -> bool {
        self.book.as_ref().is_some_and(|b| b.has_inline(word)) || self.dictionary.as_ref().is_some_and(|d| d.knows(word))
    }
}

/// What of each page goes into words selected over pages, from what is selected on each page, its text and the texts of
/// the pages near it. Where the words run on to the next page, what stands below the text (the notes, the page's number)
/// is left out, and so is what stands above it on the next (its running head and number). Words chosen in the notes are
/// a note: on the first page the notes stay, and on the next it goes on in its notes, where the words reach them.
fn running_on(selected: &[(usize, Range<usize>, &cb_pdf::PageText, Vec<&cb_pdf::PageText>)]) -> Vec<(usize, Range<usize>)> {
    let (Some(top), Some(bottom)) = (selected.first(), selected.last()) else { return Vec::new() };
    let (first, last) = (top.0, bottom.0);
    let in_notes = top.2.notes().is_some_and(|notes| top.1.start >= notes.start);
    selected
        .iter()
        .map(|(page, range, text, near)| {
            let (page, mut range) = (*page, range.clone());
            let notes = text.notes().filter(|_| in_notes);
            if page < last {
                let end = notes.as_ref().map_or_else(|| text.body_end(), |notes| notes.end);
                range.end = range.end.min(end).max(range.start);
            }
            if page > first {
                let start = match &notes {
                    Some(notes) if range.end > notes.start => notes.start,
                    _ => text.body_start_among(near),
                };
                range.start = range.start.max(start).min(range.end);
            }
            (page, range)
        })
        .collect()
}

impl ReaderScreen {
    /// The page at a point of the window, and the point on that page as it is printed.
    fn on_paper(&self, at: Point<Pixels>) -> Option<(usize, f32, f32)> {
        if self.laid.tops.is_empty() {
            return None;
        }
        let at = at - self.scroll.bounds().origin - self.scroll.offset();
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let page = self.laid.page_at(y);
        Some((page, (x - self.laid.left(page)) / self.laid.k, (y - self.laid.tops[page]) / self.laid.k))
    }

    fn spot(&mut self, at: Point<Pixels>) -> Option<Spot> {
        let (page, x, y) = self.on_paper(at)?;
        Some((page, self.text_of(page).at(x, y)?))
    }

    pub(super) fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        (self.chosen, self.removed) = (None, None);
        let spot = self.spot(e.position);
        self.selected = match (spot, self.selected) {
            (Some((page, at)), _) if e.click_count > 1 => {
                let word = self.text_of(page).word_at(at);
                Some(((page, word.start), (page, word.end)))
            }
            (Some(spot), Some((from, _))) if e.modifiers.shift => Some((from, spot)),
            (spot, _) => spot.map(|spot| (spot, spot)),
        };
        if spot.is_none() && e.click_count > 1 {
            self.say_picture(e.position, window, cx);
        }
        self.selecting = true;
        cx.notify();
    }

    pub(super) fn mouse_moved(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        // The button was let go where nobody heard of it.
        if e.pressed_button != Some(MouseButton::Left) {
            self.selecting = false;
            return cx.notify();
        }
        match (self.spot(e.position), self.selected) {
            (Some(spot), Some((from, to))) if spot != to => {
                self.selected = Some((from, spot));
                cx.notify();
            }
            (None, None) => self.say_picture(e.position, window, cx),
            _ => {}
        }
    }

    pub(super) fn mouse_up(&mut self, e: &MouseUpEvent, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.selecting) {
            return;
        }
        if self.selected.is_none_or(|(from, to)| from == to) {
            self.selected = None;
            self.chosen = self.mark_at(e.position);
        }
        cx.notify();
    }

    /// Says once why nothing can be selected, on a page that has no text.
    fn say_picture(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((page, ..)) = self.on_paper(at) else { return };
        if !self.said_picture && self.text_of(page).chars.is_empty() {
            self.said_picture = true;
            set_status(window, cx, self.why_no_words(page));
        }
    }

    fn mark_at(&mut self, at: Point<Pixels>) -> Option<BookMarkId> {
        let (page, x, y) = self.on_paper(at)?;
        let text = self.text_of(page);
        let on = |m: &&BookMark| {
            let boxes = text.boxes(m.start as usize..m.end as usize);
            m.page as usize == page && boxes.iter().any(|b| b[0] <= x && x <= b[2] && b[1] - 1. <= y && y <= b[3] + 1.)
        };
        self.marks.iter().rev().find(on).map(|m| m.id)
    }

    /// A mark was clicked, or the keyboard pressed it.
    pub(super) fn choose(&mut self, id: BookMarkId, cx: &mut Context<Self>) {
        if self.selected.is_none_or(|(from, to)| from == to) {
            (self.selected, self.chosen, self.removed) = (None, Some(id), None);
            cx.notify();
        }
    }

    /// What is selected on a page.
    pub(super) fn selected_on(&self, page: usize) -> Option<Range<usize>> {
        let (a, b) = self.selected?;
        let (from, to) = (a.min(b), a.max(b));
        if from == to || page < from.0 || page > to.0 {
            return None;
        }
        let start = if page == from.0 { from.1 } else { 0 };
        Some(start..if page == to.0 { to.1 } else { self.texts.get(&page)?.text.len() })
    }

    /// The words that are selected, or those of the mark that was clicked.
    fn passage(&mut self, cx: &App) -> Option<Passage> {
        if let Some(m) = self.marks.iter().find(|m| self.chosen == Some(m.id)) {
            let parts = vec![(m.page as usize, m.start as usize..m.end as usize)];
            return Some(Passage { words: m.words.clone(), from: m.label.clone(), to: m.label.clone(), parts });
        }
        let (a, b) = self.selected?;
        let (first, last) = (a.0.min(b.0), a.0.max(b.0));
        for page in first..last + 1 {
            self.text_of(page);
        }
        let selected: Vec<_> = (first..last + 1)
            .filter_map(|page| Some((page, self.selected_on(page)?, &**self.texts.get(&page)?, self.near(page))))
            .collect();
        let there = running_on(&selected);
        let known = self.known(cx);
        let parts: Vec<_> = there.into_iter().filter(|(page, range)| !self.words_on(*page, range.clone(), &known).is_empty()).collect();
        let mut words = String::new();
        let mut before: Option<usize> = None;
        for (page, range) in &parts {
            let these = self.words_on(*page, range.clone(), &known);
            words = match before.and_then(|p| Some((p, self.texts.get(&p)?))) {
                Some((p, text)) => text.quote_on(&words, &these, &self.near(p), Some(&known)),
                None => these,
            };
            before = Some(*page);
        }
        let (from, to) = (self.label(parts.first()?.0), self.label(parts.last()?.0));
        Some(Passage { words, from, to, parts })
    }

    fn words_on(&self, page: usize, range: Range<usize>, known: &Known) -> String {
        let near = self.near(page);
        self.texts.get(&page).map(|t| t.quote_among(range, &near, Some(known)).trim().to_owned()).unwrap_or_default()
    }

    /// What tells a word divided at the end of a line from two: the words of the whole book, once they were gathered
    /// (`opened` has them gathered apart), and the dictionary of the essays, once it was read.
    fn known(&self, cx: &App) -> Known {
        Known { book: self.open.as_ref().and_then(|o| o.book.lexicon_ready()), dictionary: crate::spelling::dictionary(cx) }
    }

    /// The words of the pages near one that are at hand, but not its own.
    fn near(&self, page: usize) -> Vec<&cb_pdf::PageText> {
        let pages = page.saturating_sub(NEAR)..page + NEAR + 1;
        pages.filter(|p| *p != page).filter_map(|p| self.texts.get(&p).map(|t| &**t)).collect()
    }

    /// Puts the words in the essay used last, at its caret, and marks them in the book. The footnote cites the book as
    /// a work, in the citation style chosen, at its classical reference if it has one, else at the page.
    pub fn quote_in_essay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(passage), Some(row)) = (self.passage(cx), self.row.clone()) else { return };
        let Some(essay) = last_essay(cx) else { return set_status(window, cx, "Open an essay first") };
        let (book, ends) = (self.open.as_ref().map(|o| o.book.clone()), passage.ends());
        // The margins of earlier pages may be read for it, so not on this thread.
        let reference = cx.background_executor().spawn(async move {
            let (from, to) = ends?;
            book?.reference_between(from, to)
        });
        self.mark(&passage, window, cx);
        self.selected = None;
        cx.notify();
        cx.spawn_in(window, async move |_, cx| {
            let reference = reference.await;
            let place = place_of(reference.as_deref(), &passage.from, &passage.to);
            // The words go in all the same if it can't be cited, with where they are from in plain words.
            let source = reference.map_or_else(|| source_of(&row, &passage.from, &passage.to), |r| source_at(&row, &r));
            let plain = quotation(&passage.words, &source);
            insert_cited(essay, row.id, place, passage.words, plain, cx).await;
        })
        .detach();
    }

    pub fn mark_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_none() {
            return;
        }
        if let Some(passage) = self.passage(cx) {
            self.mark(&passage, window, cx);
        }
        self.selected = None;
        cx.notify();
    }

    /// Marks the words in the book, on each of their pages, unless they are marked already.
    fn mark(&mut self, passage: &Passage, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.known(cx);
        for (page, range) in &passage.parts {
            let (on, start, end) = (*page as u32, range.start as u32, range.end as u32);
            if self.marks.iter().any(|m| m.page == on && m.start <= start && end <= m.end) {
                continue;
            }
            let mark = BookMark {
                id: BookMarkId::new(),
                book: self.id,
                page: on,
                start,
                end,
                words: self.words_on(*page, range.clone(), &known),
                label: self.label(*page),
                created_at: Timestamp::now(),
            };
            let kept = cb_ui_kit::core(cx).keep_book_mark(mark.clone());
            self.keep(kept, "Couldn't keep the mark", window, cx);
            self.marks.push(mark);
        }
    }

    /// Takes away the mark that was clicked. "Undo" stands in its place until something else is clicked.
    pub fn remove_mark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.marks.iter().position(|m| self.chosen == Some(m.id)) else { return };
        let mark = self.marks.remove(ix);
        let gone = cb_ui_kit::core(cx).delete_book_mark(mark.id);
        self.keep(gone, "Couldn't remove the mark", window, cx);
        (self.chosen, self.removed) = (None, Some(mark));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn undo_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mark) = self.removed.take() else { return };
        let back = cb_ui_kit::core(cx).restore_book_mark(mark.id);
        self.keep(back, "Couldn't bring the mark back", window, cx);
        self.marks.push(mark);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub fn copy_words(&mut self, cx: &mut Context<Self>) {
        if let Some(passage) = self.passage(cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(passage.words));
        }
    }

    /// Begins a dialogue about the words.
    fn discuss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(p), Some(row)) = (self.passage(cx), self.row.as_ref()) else { return };
        let author = row.author.as_deref().map(|a| format!("{a}, ")).unwrap_or_default();
        let text = format!("\u{201c}{}\u{201d}\n\n{author}{}, {}", p.words, row.name(), pages(&p.from, &p.to));
        start_and_open(Seed::Text(text), None, |_, _| {}, window, cx);
    }

    /// Keeps the words as a quotation in the Common Book, with where they are from.
    fn keep_as_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(p), Some(row)) = (self.passage(cx), self.row.as_ref()) else { return };
        let source = NoteSource { author: row.author.clone(), work: row.name(), year: None };
        let kept = cb_ui_kit::core(cx).capture(Capture {
            id: EntryId::new(),
            text: p.words,
            origin: EntryOrigin::QuickCapture,
            kind_hint: Some((EntryKind::Quote, Provenance::User)),
            author: source.author.clone(),
            work: Some(source.work.clone()),
            locator: Some(pages(&p.from, &p.to)),
            user_source: Some(format!("{}, {}", source.line(), pages(&p.from, &p.to))),
            tags: Vec::new(),
            private: false,
            enrich: true,
            context: None,
        });
        cx.spawn_in(window, async move |_, cx| {
            let said = match kept.await {
                Ok(_) => "Kept in the Common Book".to_owned(),
                Err(e) => format!("Couldn't keep it: {}", e.title),
            };
            cx.update(|window, cx| set_status(window, cx, said)).ok();
        })
        .detach();
        self.chosen = None;
        cx.notify();
    }

    /// Where the bar stands: under the end of the words, from the top left of all the pages.
    fn bar_at(&mut self) -> Option<(f32, f32)> {
        let shown = self.marks.iter().find(|m| self.chosen == Some(m.id)).or(self.removed.as_ref());
        let (page, range) = match shown {
            Some(m) => (m.page as usize, m.start as usize..m.end as usize),
            None => {
                let (a, b) = self.selected.filter(|(a, b)| a != b && !self.selecting)?;
                let to = a.max(b).0;
                self.text_of(to);
                let page = (a.min(b).0..=to).rev().find(|p| self.selected_on(*p).is_some_and(|r| !r.is_empty()))?;
                (page, self.selected_on(page)?)
            }
        };
        let [_, _, x, y] = *self.text_of(page).boxes(range).last()?;
        let (x, y) = (self.laid.left(page) + x * self.laid.k, self.laid.tops[page] + y * self.laid.k);
        // It stays in sight when the page is wider than the window.
        let from = -f32::from(self.scroll.offset().x) + 8.;
        let bar = BAR * cb_ui_kit::theme::scale();
        Some(((x - bar / 2.).min(from + self.laid.room - bar - 24.).max(from), y + 6.))
    }

    pub(super) fn render_words_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (x, y) = self.bar_at()?;
        let button = |id: &'static str, label: &'static str| Button::new(id).label(label).small().ghost();
        let quote = || {
            Button::new("quote-in-essay").label("Quote in essay").small().primary().on_click(cx.listener(
                |this: &mut Self, _, window, cx| this.quote_in_essay(window, cx),
            ))
        };
        let row = div().flex().flex_row().items_center().gap(px(2.));
        let row = if self.removed.is_some() {
            row.child(shell::muted("Removed").px(px(8.)))
                .child(button("undo-mark", "Undo").on_click(cx.listener(|this, _, window, cx| this.undo_remove(window, cx))))
        } else if self.chosen.is_some() {
            row.child(quote())
                .child(button("keep-mark", "Keep in Common Book").on_click(cx.listener(|this, _, window, cx| this.keep_as_note(window, cx))))
                .child(button("remove-mark", "Remove").on_click(cx.listener(|this, _, window, cx| this.remove_mark(window, cx))))
        } else {
            row.child(quote())
                .child(button("mark-words", "Mark").on_click(cx.listener(|this, _, window, cx| this.mark_selected(window, cx))))
                .child(button("copy-words", "Copy").on_click(cx.listener(|this, _, _, cx| this.copy_words(cx))))
                .child(button("discuss-words", "Discuss").on_click(cx.listener(|this, _, window, cx| this.discuss(window, cx))))
        };
        let bar = div()
            .id("words-bar")
            .role(Role::Toolbar)
            .aria_label("What to do with the words")
            .absolute()
            .left(gpui_kit::px(x))
            .top(gpui_kit::px(y))
            .p(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(c(colors::BORDER_STRONG))
            .bg(c(colors::POPOVER))
            .shadow_md()
            .cursor_default()
            .block_mouse_except_scroll()
            .child(row);
        Some(bar.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_words_go_into_the_sentence_and_long_ones_stand_alone() {
        let source = "Aristotle, *Metaphysics*, p. 214.";
        let short = quotation("All men by nature [desire] to know.", source);
        assert_eq!(short, "“All men by nature \\[desire\\] to know.”[^1]\n\n[^1]: Aristotle, *Metaphysics*, p. 214.");
        let long = quotation(&format!("1. {}", "to know ".repeat(20)), source);
        assert!(long.starts_with("> 1\\. to know to know"), "{long}");
        assert!(long.contains("to know[^1]\n\n[^1]: Aristotle"), "{long}");
    }

    #[test]
    fn a_source_says_what_is_known() {
        let mut book = BookFile {
            id: cb_types::BookId::new(),
            path: "C:\\Books\\scan_12.pdf".into(),
            title: Some("Metaphysics".into()),
            author: Some("Aristotle".into()),
            page: 0,
            place: 0.,
            zoom: 0.,
            opened_at: Timestamp::now(),
        };
        assert_eq!(source_of(&book, "214", "215"), "Aristotle, *Metaphysics*, pp. 214–215.");
        (book.title, book.author) = (None, None);
        assert_eq!(source_of(&book, "xii", "xii"), "*scan\\_12*, p. xii.");
        (book.title, book.author) = (Some("Republic".into()), Some("Plato".into()));
        assert_eq!(source_at(&book, "514a\u{2013}b"), "Plato, *Republic* 514a\u{2013}b.");
        assert_eq!(place_of(Some("1028a10\u{2013}15"), "3", "3"), "1028a10\u{2013}15");
        assert_eq!(place_of(None, "214", "215"), "pp. 214\u{2013}215");
    }

    #[test]
    fn a_book_cited_as_a_work_gives_its_footnote() {
        let text = quotation_cited("All men by nature", "[^aristotle-metaphysics_b]\n\n[^aristotle-metaphysics_b]: Aristotle, *Metaphysics*, 214.");
        assert_eq!(text, "“All men by nature”[^aristotle-metaphysics_b]\n\n[^aristotle-metaphysics_b]: Aristotle, *Metaphysics*, 214.");
    }

    /// A line of words as Windows reads them in a picture of type `size` points high, from `x` at `y`: each word's box
    /// reaches up to the tops of capitals, figures and tall letters and down to the tails of g, j, p, q and y, and each
    /// letter is half as wide as the type is high.
    fn read(words: &str, x: f32, y: f32, size: f32) -> Vec<cb_pdf::GivenWord> {
        let mut at = x;
        let mut line = Vec::new();
        for w in words.split(' ') {
            let tall = w.chars().any(|c| c.is_uppercase() || c.is_ascii_digit() || "bdfhijklt".contains(c));
            let tails = w.chars().any(|c| "gjpqy".contains(c));
            let wide = 0.5 * size * w.chars().count() as f32;
            let (top, bottom) = (if tall { y } else { y + 0.3 * size }, if tails { y + size } else { y + 0.75 * size });
            line.push((w.to_owned(), [at, top, at + wide, bottom]));
            at += wide + 0.3 * size;
        }
        line
    }

    #[test]
    fn words_over_a_page_break_keep_to_the_text_or_to_the_note_they_are_in() {
        let text = [
            read("the delight they take in their senses; for apart", 50., 40., 10.),
            read("from their usefulness they are loved for their", 50., 54., 10.),
        ];
        // The first page's last line has no letter with a tail, so it is lower than the rest; a note below runs on.
        let mut first = text.to_vec();
        first.extend([
            read("own sake, and above all others the sense of sight.", 50., 68., 10.),
            read("it does. Hence the latter are", 50., 82., 10.),
            read("1 i. e., the heavenly bodies, which go round", 50., 110., 7.),
            read("for ever in their circles, as is said", 50., 119., 7.),
            read("24", 150., 132., 7.),
        ]);
        // The next page has its running head, with its number set apart, and the note going on below its text.
        let mut head = read("25", 50., 20., 10.);
        head.extend(read("ARISTOTLE ON HIS PREDECESSORS.", 110., 20., 10.));
        let mut second = vec![head];
        second.extend(text.iter().cloned());
        second.push(read("below in the present book.", 50., 82., 7.));
        let (first, second) = (cb_pdf::PageText::of_lines(&first), cb_pdf::PageText::of_lines(&second));
        let at = |page: &cb_pdf::PageText, words: &str| page.text.find(words).expect("the words");
        let selected = |from: usize, to: usize| vec![(0, from..first.text.len(), &first, vec![&second]), (1, 0..to, &second, vec![&first])];
        // Words of the text, from its last line: the notes, the page's number and the head are left out.
        let (from, to) = (at(&first, "it does"), at(&second, "for apart") + "for apart".len());
        let parts = running_on(&selected(from, to));
        assert_eq!(parts, [(0, from..at(&first, "latter are") + "latter are".len()), (1, at(&second, "the delight")..to)]);
        // Words of the note: it goes on in the notes of the next page, and the page's number is left out.
        let from = at(&first, "i. e.");
        let parts = running_on(&selected(from, second.text.len()));
        assert_eq!(parts, [(0, from..at(&first, "as is said") + "as is said".len()), (1, at(&second, "below")..second.text.len())]);
    }

    #[test]
    fn the_margin_numbers_of_a_book_give_the_place() {
        let book = cb_pdf::Book::from_bytes(cb_pdf::made::republic()).expect("it opens");
        let text = book.text(0).text;
        let at = text.find("den").expect("words of the first page");
        let place = place_of(book.reference_at(0, at).as_deref(), "1", "1");
        assert!(place.starts_with("514"), "{place}");
        let plain = cb_pdf::Book::from_bytes(cb_pdf::made::metaphysics()).expect("it opens");
        assert_eq!(place_of(plain.reference_between((0, 0), (0, 10)).as_deref(), "214", "214"), "p. 214");
    }
}
