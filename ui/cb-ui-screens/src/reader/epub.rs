//! A book that is an EPUB file: its words in the reading type of essays, one chapter after another, with the chapters
//! in the contents menu, finding words, and the words one selects quoted in the essay with the book and the chapter in a
//! footnote ("Plato, *The Republic*, bk. VII."). The text is a read-only RichTextView; marks in the book have a quiet
//! line under them. Where one is in the book is kept as the chapter and how many paragraphs into it.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cb_epub::{EpubError, Kind};
use cb_richtext::{Position, Selection};
use cb_types::{BookFile, BookMark, BookMarkId, Timestamp};
use cb_ui_kit::shell;
use cb_ui_kit::theme::{c, colors, px};
use cb_ui_richtext::RichTextView;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement, KeyDownEvent,
    ParentElement as _, Role, StatefulInteractiveElement as _, Styled as _, Subscription, Task, Window, div,
};

use super::words::{escaped, quotation, quotation_cited};
use super::{
    CONTEXT, CopyWords, FindInBook, FitWidth, LeaveBar, MarkWords, NameTheBook, Problem, QuoteInEssay, ReaderScreen,
    SETTLED, ZoomIn, ZoomOut,
};
use crate::essay::last_essay;
use crate::{page_width, set_status};

/// Whether the file is an EPUB, by its name.
pub(crate) fn is_epub(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("epub"))
}

/// An EPUB that was read.
pub(super) struct Epub {
    book: Arc<cb_epub::Book>,
    pub(super) view: Entity<RichTextView>,
    /// The first paragraph of each chapter in the text.
    starts: Vec<usize>,
    finding: Option<Finding>,
    /// What was kept of the place: the chapter, and how many paragraphs into it.
    stored: (u32, f32),
    leaving: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

struct Finding {
    input: Entity<InputState>,
    hits: Vec<(cb_richtext::BlockId, Range<usize>)>,
    at: Option<usize>,
    _sub: Subscription,
}

/// Selected words of the book, and where they are.
struct Passage {
    words: String,
    /// "bk. VII", of where they begin.
    place: String,
    /// The chapter, and the bytes of its text (its paragraphs one after another, each with one byte between).
    parts: Vec<(usize, Range<usize>)>,
}

/// The book as Markdown, and how many paragraphs each chapter has in it.
fn written(book: &cb_epub::Book) -> (String, Vec<usize>) {
    let mut all = String::new();
    let mut counts = Vec::with_capacity(book.chapters.len());
    for chapter in &book.chapters {
        let lines: Vec<String> = chapter.blocks.iter().map(line).collect();
        let text = lines.join("\n\n");
        // As many as the text has once it is read, whatever Markdown makes of a line.
        counts.push(cb_richtext::Editor::from_markdown(&text).doc.blocks.len());
        if !all.is_empty() {
            all.push_str("\n\n");
        }
        all.push_str(&text);
    }
    (all, counts)
}

/// A heading, a paragraph or a paragraph of a quotation, as a line of Markdown.
fn line(block: &cb_epub::Block) -> String {
    let mut text = String::new();
    for span in &block.spans {
        let words = escaped(&span.text);
        if !span.italic || words.trim().is_empty() {
            text.push_str(&words);
            continue;
        }
        let core = words.trim();
        let (before, after) = (&words[..words.len() - words.trim_start().len()], &words[words.trim_end().len()..]);
        text.push_str(&format!("{before}*{core}*{after}"));
    }
    match block.kind {
        // No heading of the first level: a text that begins with one would take it for its title.
        Kind::Heading(level) => format!("{} {text}", "#".repeat(usize::from(level.clamp(1, 5)) + 1)),
        Kind::Paragraph => as_text(text),
        Kind::Quote => format!("> {}", as_text(text)),
    }
}

/// A line that begins like a list or a heading stays a line of words.
fn as_text(line: String) -> String {
    if line.starts_with(['-', '+', '#', '=']) {
        return format!("\\{line}");
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    match line.as_bytes().get(digits) {
        Some(b'.' | b')') if digits > 0 => format!("{}\\{}", &line[..digits], &line[digits..]),
        _ => line,
    }
}

/// "Plato, *The Republic*, bk. VII."
fn source_of(book: &BookFile, place: &str) -> String {
    let author = book.author.as_deref().map(|a| format!("{}, ", escaped(a))).unwrap_or_default();
    format!("{author}*{}*, {}.", escaped(&book.name()), escaped(place))
}

impl Epub {
    /// The chapter a paragraph of the text is in.
    fn chapter_of(&self, ix: usize) -> usize {
        self.starts.partition_point(|s| *s <= ix).saturating_sub(1)
    }

    /// The paragraph at the top of the window, and how much of it is scrolled away.
    fn top(&self, cx: &App) -> f32 {
        self.view.read(cx).place().1
    }

    /// The chapter at the top of the window, and how many paragraphs into it.
    fn left_at(&self, cx: &App) -> (u32, f32) {
        let top = self.top(cx);
        let chapter = self.chapter_of(top as usize);
        (chapter as u32, (top - self.starts[chapter] as f32).max(0.))
    }

    /// Where a paragraph's words begin in the text of its chapter.
    fn offset_in_chapter(&self, ix: usize, cx: &App) -> usize {
        let blocks = &self.view.read(cx).editor.doc.blocks;
        let from = self.starts[self.chapter_of(ix)];
        blocks[from..ix].iter().map(|b| b.inline.len() + 1).sum()
    }

    /// The paragraphs a stretch of a chapter's text is in, with what of each.
    fn in_paragraphs(&self, chapter: usize, range: Range<usize>, cx: &App) -> Vec<(cb_richtext::BlockId, Range<usize>)> {
        let blocks = &self.view.read(cx).editor.doc.blocks;
        let (from, to) = (self.starts[chapter], self.starts.get(chapter + 1).copied().unwrap_or(blocks.len()));
        let mut at = 0;
        let mut out = Vec::new();
        for b in &blocks[from.min(blocks.len())..to.min(blocks.len())] {
            let (start, end) = (range.start.max(at), range.end.min(at + b.inline.len()));
            if start < end {
                out.push((b.id, start - at..end - at));
            }
            at += b.inline.len() + 1;
        }
        out
    }
}

impl ReaderScreen {
    pub(super) fn read_epub(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        let reading = cx.background_executor().spawn(async move { cb_epub::open(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let read = reading.await;
            this.update_in(cx, |this, window, cx| {
                match read {
                    Ok(book) => this.epub_opened(book, window, cx),
                    Err(EpubError::NotFound) => this.problem = Some(Problem::Gone),
                    Err(EpubError::Locked) => this.problem = Some(Problem::Protected),
                    Err(EpubError::Damaged(_)) => this.problem = Some(Problem::Damaged),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn epub_opened(&mut self, book: cb_epub::Book, window: &mut Window, cx: &mut Context<Self>) {
        let unnamed = self.row.as_ref().is_some_and(|r| r.title.is_none() && r.author.is_none());
        if unnamed && (book.title.is_some() || book.author.is_some()) {
            self.name(book.title.clone(), book.author.clone(), window, cx);
        }
        let (markdown, counts) = written(&book);
        let prose = cb_ui_kit::families(cx).prose;
        let view = cx.new(|cx| {
            let mut v = RichTextView::new(&markdown, window, cx);
            v.use_studio_style(prose);
            v.read_only = true;
            v.name = "Text of the book".into();
            let (quote, mark): (Box<dyn gpui_kit::Action>, Box<dyn gpui_kit::Action>) = (Box::new(QuoteInEssay), Box::new(MarkWords));
            v.selection_commands = vec![("Quote in essay".into(), quote), ("Mark".into(), mark)];
            v
        });
        let look = crate::essay_look::follow(&view, cx);
        let moved = cx.observe(&view, |this, _, cx| {
            this.epub_moved(cx);
            cx.notify();
        });
        let mut starts = Vec::with_capacity(counts.len());
        let mut at = 0;
        for count in counts {
            starts.push(at);
            at += count;
        }
        let (chapter, place) = self.row.as_ref().map(|r| (r.page, r.place)).unwrap_or_default();
        let chapter = (chapter as usize).min(starts.len().saturating_sub(1));
        self.epub = Some(Epub {
            book: Arc::new(book),
            view: view.clone(),
            starts,
            finding: None,
            stored: (chapter as u32, place),
            leaving: None,
            _subs: vec![look, moved],
        });
        self.underline_marks(cx);
        // Opened to show where a quotation in the essay was taken from: there, not where one left off.
        if let Some(asked) = self.quoted.take()
            && self.show_quoted_epub(&asked.words, cx)
        {
            return;
        }
        let top = self.epub.as_ref().map(|e| e.starts[chapter] as f32 + place.max(0.)).unwrap_or_default();
        let first = self.epub.as_ref().map(|e| e.starts[chapter]).unwrap_or_default();
        let blocks = &view.read(cx).editor.doc.blocks;
        let caret: usize = blocks[..first.min(blocks.len())].iter().map(|b| b.inline.len() + 1).sum();
        view.update(cx, |v, cx| v.go_to_place(caret, top, window, cx));
    }

    /// The text is there.
    pub fn epub_is_open(&self) -> bool {
        self.epub.is_some()
    }

    /// The text of the book, for tests.
    pub fn epub_text(&self) -> Option<Entity<RichTextView>> {
        self.epub.as_ref().map(|e| e.view.clone())
    }

    /// The chapter at the top of the window.
    pub fn epub_chapter(&self, cx: &App) -> Option<usize> {
        self.epub.as_ref().map(|e| e.left_at(cx).0 as usize)
    }

    /// The lines of the contents.
    pub fn epub_contents(&self) -> Vec<String> {
        self.epub.as_ref().map(|e| e.book.contents.iter().map(|l| l.name.clone()).collect()).unwrap_or_default()
    }

    /// Chooses the marked words a quotation in the essay was taken from, and brings them into the window. False when
    /// no mark of the book has its words.
    pub(super) fn show_quoted_epub(&mut self, words: &str, cx: &mut Context<Self>) -> bool {
        let Some(e) = &self.epub else { return false };
        let Some(mark) = super::back::quoted_from(&self.marks, words) else { return false };
        if mark.page as usize >= e.starts.len() {
            return false;
        }
        let parts = e.in_paragraphs(mark.page as usize, mark.start as usize..mark.end as usize, cx);
        let (Some(first), Some(last)) = (parts.first(), parts.last()) else { return false };
        let (anchor, head) = (Position { block: first.0, offset: first.1.start }, Position { block: last.0, offset: last.1.end });
        e.view.update(cx, |v, cx| {
            v.editor.set_selection(Selection { anchor, head });
            v.shared.borrow_mut().autoscroll = true;
            cx.notify();
        });
        true
    }

    /// Shows the part of the book a line of the contents goes to.
    pub fn go_to_part(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = &self.epub else { return };
        let Some(entry) = e.book.contents.get(line) else { return };
        let ix = e.starts[entry.chapter] + entry.block;
        let id = e.view.read(cx).editor.doc.blocks.get(ix).map(|b| b.id);
        if let Some(id) = id {
            e.view.update(cx, |v, cx| v.go_to_block(id, window, cx));
        }
    }

    /// Keeps where one is in the book, if that changed.
    pub(super) fn leave_epub(&self, cx: &App) -> Option<cb_api::Pending<()>> {
        let e = self.epub.as_ref()?;
        let (chapter, place) = e.left_at(cx);
        ((chapter, place) != e.stored).then(|| cb_ui_kit::core(cx).leave_book(self.id, chapter, place, 0.))
    }

    /// The text was scrolled, or something in it changed: where one is is kept once one stays there a moment.
    fn epub_moved(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &mut self.epub else { return };
        if e.left_at(cx) == e.stored {
            return;
        }
        e.leaving = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLED).await;
            let left = this.update(cx, |this, cx| {
                let left = this.leave_epub(cx);
                if let Some(e) = &mut this.epub {
                    e.stored = e.left_at(cx);
                }
                left
            });
            if let Ok(Some(left)) = left {
                left.await.ok();
            }
        }));
    }

    /// The marks of the book have a quiet line under them.
    fn underline_marks(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.epub else { return };
        let lines: Vec<_> = self
            .marks
            .iter()
            .filter(|m| (m.page as usize) < e.starts.len())
            .flat_map(|m| e.in_paragraphs(m.page as usize, m.start as usize..m.end as usize, cx))
            .collect();
        e.view.update(cx, |v, cx| {
            v.underlined = lines;
            cx.notify();
        });
    }

    /// The words that are selected.
    fn epub_passage(&self, cx: &App) -> Option<Passage> {
        let e = self.epub.as_ref()?;
        let v = e.view.read(cx);
        if v.editor.selection().is_collapsed() {
            return None;
        }
        let words = v.editor.selected_plain().trim().to_owned();
        let blocks = &v.editor.doc.blocks;
        let mut parts: Vec<(usize, Range<usize>)> = Vec::new();
        let mut place = None;
        for (id, range) in v.editor.selected_ranges() {
            let Some(ix) = blocks.iter().position(|b| b.id == id) else { continue };
            if range.is_empty() {
                continue;
            }
            let chapter = e.chapter_of(ix);
            place.get_or_insert_with(|| e.book.place_name(chapter, ix - e.starts[chapter]));
            let base = e.offset_in_chapter(ix, cx);
            let range = base + range.start..base + range.end;
            match parts.last_mut() {
                Some((c, r)) if *c == chapter => r.end = range.end,
                _ => parts.push((chapter, range)),
            }
        }
        (!words.is_empty()).then_some(())?;
        Some(Passage { words, place: place?, parts })
    }

    /// Puts the words in the essay used last, at its caret, and marks them in the book. The footnote cites the book as
    /// a work, in the citation style chosen, at its chapter or section, as a PDF's quotation does at its page.
    pub(super) fn quote_epub(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(passage), Some(row)) = (self.epub_passage(cx), self.row.clone()) else { return };
        let Some(essay) = last_essay(cx) else { return set_status(window, cx, "Open an essay first") };
        let before = essay.read(cx).editor.read(cx).labels_before_caret();
        let cited = cb_ui_kit::core(cx).cite_book(row.id, passage.place.clone(), before);
        self.mark_epub(&passage, window, cx);
        cx.notify();
        cx.spawn_in(window, async move |_, cx| {
            let text = match cited.await {
                Ok(footnote) => quotation_cited(&passage.words, &footnote),
                // The words go in all the same, with where they are from in plain words.
                Err(_) => quotation(&passage.words, &source_of(&row, &passage.place)),
            };
            cx.update(|window, cx| {
                let title = essay.read(cx).title();
                essay.update(cx, |e, cx| {
                    e.uncover_text(cx);
                    e.editor.update(cx, |v, cx| v.insert_at_caret(&text, window, cx));
                });
                set_status(window, cx, format!("Quoted in {title}"));
            })
            .ok();
        })
        .detach();
    }

    fn mark_selected_epub(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(passage) = self.epub_passage(cx) {
            self.mark_epub(&passage, window, cx);
        }
    }

    /// Marks the words in the book, in each of their chapters, unless they are marked already.
    fn mark_epub(&mut self, passage: &Passage, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = &self.epub else { return };
        let mut new = Vec::new();
        for (chapter, range) in &passage.parts {
            let (on, start, end) = (*chapter as u32, range.start as u32, range.end as u32);
            if self.marks.iter().any(|m| m.page == on && m.start <= start && end <= m.end) {
                continue;
            }
            let blocks = &e.view.read(cx).editor.doc.blocks;
            let words: Vec<String> = e
                .in_paragraphs(*chapter, range.clone(), cx)
                .into_iter()
                .filter_map(|(id, r)| blocks.iter().find(|b| b.id == id).map(|b| b.inline.text[r].to_owned()))
                .collect();
            let first = e.in_paragraphs(*chapter, range.clone(), cx).first().map(|(id, _)| *id);
            let ix = first.and_then(|id| blocks.iter().position(|b| b.id == id)).unwrap_or(e.starts[*chapter]);
            new.push(BookMark {
                id: BookMarkId::new(),
                book: self.id,
                page: on,
                start,
                end,
                words: words.join("\n"),
                label: e.book.place_name(*chapter, ix - e.starts[*chapter]),
                created_at: Timestamp::now(),
            });
        }
        for mark in new {
            let kept = cb_ui_kit::core(cx).keep_book_mark(mark.clone());
            self.keep(kept, "Couldn't keep the mark", window, cx);
            self.marks.push(mark);
        }
        self.underline_marks(cx);
    }

    /// The mark the caret is in, while nothing is selected.
    fn epub_mark_at_caret(&self, cx: &App) -> Option<BookMarkId> {
        let e = self.epub.as_ref()?;
        let v = e.view.read(cx);
        let caret = v.editor.selection();
        if !caret.is_collapsed() {
            return None;
        }
        let ix = v.editor.doc.blocks.iter().position(|b| b.id == caret.head.block)?;
        let chapter = e.chapter_of(ix) as u32;
        let at = (e.offset_in_chapter(ix, cx) + caret.head.offset) as u32;
        self.marks.iter().rev().find(|m| m.page == chapter && m.start <= at && at <= m.end).map(|m| m.id)
    }

    /// Takes away the mark the caret is in.
    pub fn remove_epub_mark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.epub_mark_at_caret(cx) else { return };
        let Some(ix) = self.marks.iter().position(|m| m.id == id) else { return };
        let mark = self.marks.remove(ix);
        let gone = cb_ui_kit::core(cx).delete_book_mark(mark.id);
        self.keep(gone, "Couldn't remove the mark", window, cx);
        self.underline_marks(cx);
        set_status(window, cx, "Mark removed");
        cx.notify();
    }

    fn copy_epub(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.epub else { return };
        e.view.update(cx, |v, cx| {
            v.copy(cx);
        });
    }

    pub(super) fn find_epub(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.naming = None;
        let Some(e) = &mut self.epub else { return };
        if e.finding.is_none() {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find in the book"));
            let sub = cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => this.search_epub(cx),
                InputEvent::PressEnter { shift, .. } => this.next_found_epub(!*shift, cx),
                _ => {}
            });
            e.finding = Some(Finding { input, hits: Vec::new(), at: None, _sub: sub });
        }
        if let Some(f) = &e.finding {
            let input = f.input.clone();
            input.update(cx, |i, cx| i.focus(window, cx));
        }
        cx.notify();
    }

    /// Looks for the words in the whole book. Capitals do not count.
    fn search_epub(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &mut self.epub else { return };
        let top = e.top(cx) as usize;
        let Some(f) = &mut e.finding else { return };
        let wanted = f.input.read(cx).value().trim().to_lowercase();
        let blocks = &e.view.read(cx).editor.doc.blocks;
        let mut hits = Vec::new();
        // The first one from the top of the window on.
        let mut here = None;
        if !wanted.is_empty() {
            for (ix, b) in blocks.iter().enumerate() {
                let lower = b.inline.text.to_lowercase();
                // Where making it small changes its length, only the same capitals are found.
                let text = if lower.len() == b.inline.text.len() { lower.as_str() } else { b.inline.text.as_str() };
                if ix >= top && here.is_none() && text.contains(wanted.as_str()) {
                    here = Some(hits.len());
                }
                hits.extend(text.match_indices(wanted.as_str()).map(|(at, w)| (b.id, at..at + w.len())));
            }
        }
        f.at = here.or((!hits.is_empty()).then_some(0));
        f.hits = hits.clone();
        e.view.update(cx, |v, cx| {
            v.highlights = hits;
            cx.notify();
        });
        self.show_found_epub(cx);
        cx.notify();
    }

    fn next_found_epub(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(f) = self.epub.as_mut().and_then(|e| e.finding.as_mut()).filter(|f| !f.hits.is_empty()) else { return };
        let many = f.hits.len();
        f.at = Some(match (f.at, forward) {
            (Some(at), true) => (at + 1) % many,
            (Some(at), false) => (at + many - 1) % many,
            (None, _) => 0,
        });
        self.show_found_epub(cx);
        cx.notify();
    }

    /// Selects what was found and brings it into sight. The keyboard stays in the box.
    fn show_found_epub(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.epub else { return };
        let Some((id, range)) = e.finding.as_ref().and_then(|f| f.hits.get(f.at?).cloned()) else { return };
        e.view.update(cx, |v, cx| {
            let (anchor, head) = (Position { block: id, offset: range.start }, Position { block: id, offset: range.end });
            v.editor.set_selection(Selection { anchor, head });
            v.shared.borrow_mut().autoscroll = true;
            cx.notify();
        });
    }

    fn stop_finding_epub(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(e) = &mut self.epub else { return false };
        if e.finding.take().is_none() {
            return false;
        }
        e.view.update(cx, |v, cx| {
            v.highlights.clear();
            v.focus_editor(window, cx);
            cx.notify();
        });
        cx.notify();
        true
    }

    fn leave_bar_epub(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stop_finding_epub(window, cx) {
            return;
        }
        if self.naming.take().is_some() {
            window.focus(&self.focus, cx);
            return cx.notify();
        }
        cx.propagate();
    }

    fn zoom_epub(&mut self, by: Option<f32>, cx: &mut Context<Self>) {
        let Some(e) = &self.epub else { return };
        e.view.update(cx, |v, cx| {
            let zoom = by.map(|by| (v.zoom() * by).clamp(0.5, 3.)).unwrap_or(1.);
            v.set_zoom(zoom, cx);
        });
    }

    /// The keys that scroll, while the page itself has the keyboard rather than the text.
    fn epub_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(book) = &self.epub else { return };
        let by = match e.keystroke.key.as_str() {
            _ if e.keystroke.modifiers.modified() => return,
            "down" => 48.,
            "up" => -48.,
            "pagedown" | "space" => 480.,
            "pageup" => -480.,
            _ => return,
        };
        book.view.update(cx, |v, cx| v.scroll_by(px(by), cx));
        cx.stop_propagation();
    }

    pub(super) fn render_epub(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let width = page_width(cx.entity_id(), window, cx);
        let body = match (self.problem, &self.epub) {
            (Some(problem), _) => self.render_problem(problem, cx),
            (None, Some(e)) => {
                let view = e.view.clone();
                let top = px(28.);
                let text = div().flex_1().min_w_0().h_full().pt(top).px(px(crate::around_text(width)));
                let text = text.on_scroll(cx.listener(|this, e, window, cx| {
                    if let Some(book) = &this.epub {
                        book.view.update(cx, |v, cx| v.wheel(e, window, cx));
                    }
                }));
                let text = text.child(view.clone());
                cb_ui_kit::around("book-text", &view.read(cx).scroll_handle(), text).free(top).into_any_element()
            }
            (None, None) => div().flex_1().into_any_element(),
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
                    this.epub_key(e, cx);
                }
            }))
            // Ctrl+F in the text finds in the whole book, not only in what the text box holds.
            .capture_action(cx.listener(|this, _: &cb_ui_richtext::Find, window, cx| {
                this.find_epub(window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &FindInBook, window, cx| this.find_epub(window, cx)))
            .on_action(cx.listener(|this, _: &QuoteInEssay, window, cx| this.quote_epub(window, cx)))
            .on_action(cx.listener(|this, _: &MarkWords, window, cx| this.mark_selected_epub(window, cx)))
            .on_action(cx.listener(|this, _: &CopyWords, _, cx| this.copy_epub(cx)))
            .on_action(cx.listener(|this, _: &LeaveBar, window, cx| this.leave_bar_epub(window, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_epub(Some(1.1), cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_epub(Some(1. / 1.1), cx)))
            .on_action(cx.listener(|this, _: &FitWidth, _, cx| this.zoom_epub(None, cx)))
            .on_action(cx.listener(|this, _: &NameTheBook, window, cx| this.ask_for_names(window, cx)))
            .child(self.render_epub_bar(cx))
            .children(self.render_epub_finding(cx))
            .children(self.render_naming(cx))
            .child(body)
            .into_any_element()
    }

    fn render_epub_bar(&self, cx: &mut Context<Self>) -> Div {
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
        let Some(e) = self.epub.as_ref().filter(|_| self.problem.is_none()) else { return bar };
        let me = cx.entity().downgrade();
        let selected = !e.view.read(cx).editor.selection().is_collapsed();
        let quote = selected.then(|| {
            Button::new("quote-in-essay").label("Quote in essay").small().primary().on_click(cx.listener(
                |this: &mut Self, _, window, cx| this.quote_epub(window, cx),
            ))
        });
        // The caret was put in a marked passage.
        let unmark = (!selected && self.epub_mark_at_caret(cx).is_some()).then(|| {
            Button::new("remove-mark").label("Remove mark").small().ghost().on_click(cx.listener(
                |this: &mut Self, _, window, cx| this.remove_epub_mark(window, cx),
            ))
        });
        let contents = (!e.book.contents.is_empty()).then(|| {
            let top = e.top(cx) as usize;
            let rows: Vec<(u8, String, usize)> =
                e.book.contents.iter().map(|l| (l.depth, l.name.clone(), e.starts[l.chapter] + l.block)).collect();
            let here = rows.iter().rposition(|(_, _, at)| *at <= top);
            let me = me.clone();
            Button::new("book-contents").icon(IconName::List).tooltip("Contents").small().ghost().dropdown_menu(
                move |menu, _, _| {
                    let menu = menu.max_w(px(420.)).max_h(px(480.)).scrollable(true);
                    rows.iter().enumerate().fold(menu, |menu, (ix, (depth, name, _))| {
                        let me = me.clone();
                        let name = format!("{}{name}", "\u{2003}".repeat(usize::from(*depth).min(4)));
                        menu.item(PopupMenuItem::new(name).checked(Some(ix) == here).on_click(move |_, window, cx| {
                            me.update(cx, |this, cx| this.go_to_part(ix, window, cx)).ok();
                        }))
                    })
                },
            )
        });
        let icon = |id: &'static str, glyph: IconName, name: &'static str| shell::icon_button(id, glyph, 26., colors::TEXT_NAV, name);
        let more = Button::new("book-more").icon(IconName::Ellipsis).tooltip("More actions").small().ghost().dropdown_menu(
            move |menu, _, _| {
                let names = me.clone();
                menu.item(PopupMenuItem::new("Title and author…").on_click(move |_, window, cx| {
                    names.update(cx, |this, cx| this.ask_for_names(window, cx)).ok();
                }))
            },
        );
        bar.children(quote)
            .children(unmark)
            .children(contents)
            .child(icon("find-in-book", IconName::Search, "Find").on_click(cx.listener(|this, _, window, cx| this.find_epub(window, cx))))
            .child(more)
    }

    fn render_epub_finding(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.epub.as_ref()?.finding.as_ref()?;
        let button = |id: &'static str, glyph: IconName, name: &'static str| shell::icon_button(id, glyph, 26., colors::TEXT_NAV, name);
        let typed = !f.input.read(cx).value().trim().is_empty();
        let nothing = (typed && f.hits.is_empty())
            .then(|| div().id("nothing-found").role(Role::Status).aria_label("Nothing found").child(shell::muted("Nothing found.")));
        let line = div()
            .flex_none()
            .px(px(16.))
            .py(px(6.))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.))
            .border_b_1()
            .border_color(c(colors::BORDER))
            .child(div().flex_1().min_w_0().max_w(px(360.)).child(Input::new(&f.input).small().aria_label("Find in the book")))
            .child(button("found-before", IconName::ChevronUp, "Previous").on_click(cx.listener(|this, _, _, cx| this.next_found_epub(false, cx))))
            .child(button("found-after", IconName::ChevronDown, "Next").on_click(cx.listener(|this, _, _, cx| this.next_found_epub(true, cx))))
            .children(nothing)
            .child(div().flex_1())
            .child(button("stop-finding", IconName::X, "Close").on_click(cx.listener(|this, _, window, cx| {
                this.stop_finding_epub(window, cx);
            })));
        Some(line.into_any_element())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chapter_is_written_as_markdown_with_its_italics() {
        let block = |kind, spans: &[(&str, bool)]| cb_epub::Block {
            kind,
            spans: spans.iter().map(|(t, i)| cb_epub::Span { text: (*t).to_owned(), italic: *i }).collect(),
        };
        assert_eq!(line(&block(Kind::Heading(1), &[("Book VII", false)])), "## Book VII");
        assert_eq!(line(&block(Kind::Paragraph, &[("Like ", false), ("ourselves ", true), ("I replied", false)])), "Like *ourselves* I replied");
        assert_eq!(line(&block(Kind::Quote, &[("1. Better [to be]", false)])), "> 1\\. Better \\[to be\\]");
        assert_eq!(line(&block(Kind::Paragraph, &[("* * *", false)])), "\\* \\* \\*");
    }

    #[test]
    fn the_paragraphs_of_each_chapter_are_counted() {
        let book = cb_epub::from_bytes(&cb_epub::made::republic()).expect("the made book");
        let (markdown, counts) = written(&book);
        let all = cb_richtext::Editor::from_markdown(&markdown).doc.blocks.len();
        assert_eq!(counts.iter().sum::<usize>(), all);
        assert_eq!(counts, book.chapters.iter().map(|c| c.blocks.len()).collect::<Vec<_>>());
    }
}
