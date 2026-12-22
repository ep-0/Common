//! A book that is an EPUB file: its words in the reading type of essays, one chapter after another, with the chapters
//! in the contents menu, finding words, and the words one selects quoted in the essay with the book and the chapter in a
//! footnote ("Plato, *The Republic*, bk. VII."). The text is a read-only RichTextView; marks in the book have a quiet
//! line under them. Where one is in the book is kept as the chapter and how many paragraphs into it.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cb_epub::{EpubError, Kind};
use cb_richtext::{BlockId, Position, Selection};
use cb_types::{
    BookFile, BookMark, BookMarkId, Capture, EntryId, EntryKind, EntryOrigin, NoteSource, Provenance, Seed, Timestamp,
};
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

use super::words::{escaped, insert_cited, quotation};
use super::{
    CONTEXT, CopyWords, DiscussWords, FindInBook, FitWidth, KeepInBook, LeaveBar, MarkWords, NameTheBook, Problem,
    QuoteInEssay, ReaderScreen, SETTLED, ZoomIn, ZoomOut,
};
use crate::essay::{last_essay, start_and_open};
use crate::{NARROW, page_width, set_status};

/// How long Find waits after a key before it looks through the book.
const TYPED: Duration = Duration::from_millis(150);
/// The most places Find shows: a word on every page of a long book is not gone through one by one.
const MOST_FOUND: usize = 5_000;
/// How far from where it was kept a mark's words are looked for first, in bytes of the chapter's text.
const NEAR: usize = 4_000;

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
    /// Where each paragraph is in the text, by its id.
    index: HashMap<BlockId, usize>,
    /// The words for finding: every paragraph's text with small letters, one after another with a line break between.
    folded: Arc<str>,
    /// Where each paragraph begins in `folded`; less where its chapter begins, that is where it begins in the chapter.
    begins: Arc<[usize]>,
    /// Marks whose words are no longer where they were kept, nor anywhere in their chapter: nothing is underlined for them.
    astray: HashSet<BookMarkId>,
    finding: Option<Finding>,
    /// What was kept of the place: the chapter, and how many paragraphs into it.
    stored: (u32, f32),
    leaving: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

struct Finding {
    input: Entity<InputState>,
    /// Where the words were found, in the order Next goes through them.
    hits: Vec<(BlockId, Range<usize>)>,
    at: Option<usize>,
    /// The book has places `hits` leave out: going on past the last, or back before the first, looks again.
    more: bool,
    /// The words the hits are for. While the box holds others, the book is still being looked through.
    sought: String,
    looking: Option<Task<()>>,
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

/// The book as Markdown, and where the text of each chapter begins in it.
fn written(book: &cb_epub::Book) -> (String, Vec<usize>) {
    let mut all = String::new();
    let mut begins = Vec::with_capacity(book.chapters.len());
    for chapter in &book.chapters {
        if !all.is_empty() {
            all.push_str("\n\n");
        }
        begins.push(all.len());
        for (ix, block) in chapter.blocks.iter().enumerate() {
            if ix > 0 {
                all.push_str("\n\n");
            }
            all.push_str(&line(block));
        }
    }
    (all, begins)
}

/// The book made ready away from the window: its text read once, and what is needed to find one's way in it.
struct Prepared {
    book: cb_epub::Book,
    editor: cb_richtext::Editor,
    starts: Vec<usize>,
    index: HashMap<BlockId, usize>,
    folded: Arc<str>,
    begins: Arc<[usize]>,
}

/// Reads the book's text, once, with all that is worked out from it. This is slow for a long book, so it is done in
/// the background, and the window gets it finished.
fn prepare(book: cb_epub::Book) -> Prepared {
    let (markdown, chapters) = written(&book);
    let editor = cb_richtext::Editor::from_markdown(&markdown);
    drop(markdown);
    let blocks = &editor.doc.blocks;
    // A chapter has as many paragraphs as the text has once it is read, whatever Markdown makes of a line: each
    // paragraph is in the chapter its Markdown begins in.
    let mut starts = Vec::with_capacity(chapters.len());
    let (mut ix, mut at) = (0, 0);
    for begin in chapters {
        while let Some(b) = blocks.get(ix) {
            at = b.src.as_ref().map_or(at, |s| s.range.start);
            if at >= begin {
                break;
            }
            ix += 1;
        }
        starts.push(ix);
    }
    let index = blocks.iter().enumerate().map(|(ix, b)| (b.id, ix)).collect();
    let mut folded = String::with_capacity(blocks.iter().map(|b| b.inline.len() + 1).sum());
    let mut begins = Vec::with_capacity(blocks.len());
    for b in blocks {
        if !begins.is_empty() {
            folded.push('\n');
        }
        begins.push(folded.len());
        fold_into(&b.inline.text, &mut folded);
    }
    Prepared { book, editor, starts, index, folded: folded.into(), begins: begins.into() }
}

/// Puts the words in with small letters, wherever a small letter is as long as its capital: so every place in what
/// comes out is the same place in the words.
fn fold_into(words: &str, into: &mut String) {
    for ch in words.chars() {
        if ch.is_ascii() {
            into.push(ch.to_ascii_lowercase());
            continue;
        }
        let mut small = ch.to_lowercase();
        match (small.next(), small.next()) {
            // Greek writes σ as ς at the end of a word, and has one capital for both: "ΟΔΟΣ" is "οδος". Both are as
            // long as Σ.
            (Some('ς'), None) => into.push('σ'),
            (Some(s), None) if s.len_utf8() == ch.len_utf8() => into.push(s),
            _ => into.push(ch),
        }
    }
}

/// What Find found: places as paragraphs and bytes in them, in the order Next goes through them.
#[derive(Debug, Default, PartialEq)]
struct Found {
    hits: Vec<(usize, Range<usize>)>,
    /// The book has places these leave out: Next past the last of them, or Previous before the first, looks on.
    more: bool,
}

/// The places of words (small letters) in the book's words for finding, from a byte of it on to the end: where each
/// begins, and its paragraph. Words that would run on into the next paragraph are not there.
fn places<'a>(folded: &'a str, begins: &'a [usize], sought: &'a str, from: usize) -> impl Iterator<Item = (usize, usize)> + 'a {
    folded[from..].match_indices(sought).map(move |(at, _)| at + from).filter_map(move |at| {
        let ix = begins.partition_point(|b| *b <= at).saturating_sub(1);
        let runs_on = begins.get(ix + 1).is_some_and(|next| at + sought.len() >= *next);
        (!runs_on).then_some((at, ix))
    })
}

/// Where the words are in the book, capitals aside: at most `MOST_FOUND` places. Forward, the first is the first at or
/// after `from` (a byte of the words for finding), and they go on round the end of the book; backward, the last is
/// the last before `from`, and they are those that come before it, round the beginning. Either way the next place
/// from `from` is among them, however many there are.
fn find_in(folded: &str, begins: &[usize], wanted: &str, from: usize, forward: bool) -> Found {
    let mut sought = String::with_capacity(wanted.len());
    fold_into(wanted, &mut sought);
    let from = from.min(folded.len());
    if sought.is_empty() || !folded.is_char_boundary(from) {
        return Found::default();
    }
    let sought = sought.as_str();
    let hit = |(at, ix): (usize, usize)| {
        let start = at - begins[ix];
        (ix, start..start + sought.len())
    };
    let before = move || places(folded, begins, sought, 0).take_while(move |(at, _)| *at < from);
    if forward {
        let mut all = places(folded, begins, sought, from).chain(before());
        let hits = all.by_ref().take(MOST_FOUND).map(hit).collect();
        return Found { hits, more: all.next().is_some() };
    }
    // The last of those before, and if they are not enough, the last of the book's before them.
    let mut last = std::collections::VecDeque::with_capacity(MOST_FOUND);
    let mut more = false;
    for place in before() {
        if last.len() == MOST_FOUND {
            last.pop_front();
            more = true;
        }
        last.push_back(place);
    }
    let room = MOST_FOUND - last.len();
    let mut end = std::collections::VecDeque::with_capacity(room.min(1024));
    for place in places(folded, begins, sought, from) {
        if end.len() == room {
            more = true;
            if room == 0 {
                break;
            }
            end.pop_front();
        }
        end.push_back(place);
    }
    Found { hits: end.into_iter().chain(last).map(hit).collect(), more }
}

/// Where a mark's words are in its chapter's text now: where they were kept, else the nearest place within a few pages
/// of it, else the nearest anywhere in the chapter.
fn found_again(text: &str, words: &str, at: usize) -> Option<usize> {
    if text.get(at..at + words.len()) == Some(words) {
        return Some(at);
    }
    let (mut lo, mut hi) = (at.saturating_sub(NEAR).min(text.len()), (at + words.len() + NEAR).min(text.len()));
    while !text.is_char_boundary(lo) {
        lo -= 1;
    }
    while !text.is_char_boundary(hi) {
        hi += 1;
    }
    let nearest = |within: &str, from: usize| within.match_indices(words).map(|(i, _)| i + from).min_by_key(|i| i.abs_diff(at));
    nearest(&text[lo..hi], lo).or_else(|| nearest(text, 0))
}

/// A character CommonMark counts as punctuation where a run of italics begins or ends.
fn is_mark(ch: char) -> bool {
    !ch.is_alphanumeric() && !ch.is_whitespace()
}

/// A heading, a paragraph or a paragraph of a quotation, as a line of Markdown.
fn line(block: &cb_epub::Block) -> String {
    // Italics side by side are one run: "*a**b*" would not read as italics.
    let mut spans: Vec<(String, bool)> = Vec::new();
    for span in &block.spans {
        match spans.last_mut() {
            Some((text, italic)) if *italic == span.italic => text.push_str(&span.text),
            _ => spans.push((span.text.clone(), span.italic)),
        }
    }
    let mut text = String::new();
    for (ix, (words, italic)) in spans.iter().enumerate() {
        if !*italic || words.trim().is_empty() {
            text.push_str(&escaped(words));
            continue;
        }
        let core = words.trim();
        let (lead, trail) = (&words[..words.len() - words.trim_start().len()], &words[words.trim_end().len()..]);
        let before = lead.chars().last().or_else(|| ix.checked_sub(1).and_then(|i| spans[i].0.chars().last()));
        let after = trail.chars().next().or_else(|| spans.get(ix + 1).and_then(|s| s.0.chars().next()));
        // Italics that begin or end with a mark (".", "'") right beside a letter would not open or close: "*word.*s"
        // stays as it is typed. Those marks are left upright, outside the run, and so are the spaces after (or before)
        // them: italics cannot begin or end with a space either ("word*— and so*" would not read as italics).
        let (mut upright_before, mut core) = ("", core);
        if before.is_some_and(char::is_alphanumeric) {
            (upright_before, core) = core.split_at(core.len() - core.trim_start_matches(is_mark).trim_start().len());
        }
        let mut upright_after = "";
        if after.is_some_and(char::is_alphanumeric) {
            (core, upright_after) = core.split_at(core.trim_end_matches(is_mark).trim_end().len());
        }
        if core.is_empty() {
            text.push_str(&escaped(words));
            continue;
        }
        let [lead, upright_before, core, upright_after, trail] = [lead, upright_before, core, upright_after, trail].map(escaped);
        text.push_str(&format!("{lead}{upright_before}*{core}*{upright_after}{trail}"));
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

    /// Where these words of a paragraph are in the words for finding.
    fn place_in_folded(&self, (id, range): &(BlockId, Range<usize>)) -> Option<Range<usize>> {
        let begin = self.begins.get(*self.index.get(id)?)?;
        Some(begin + range.start..begin + range.end)
    }

    /// Where a paragraph's words begin in the text of its chapter.
    fn offset_in_chapter(&self, ix: usize) -> usize {
        let from = self.starts[self.chapter_of(ix)];
        let at = |ix: usize| self.begins.get(ix).copied().unwrap_or_default();
        at(ix).saturating_sub(at(from))
    }

    /// The paragraphs of a chapter, as a range of the text's.
    fn paragraphs_of(&self, chapter: usize) -> Range<usize> {
        let all = self.begins.len();
        let from = self.starts.get(chapter).copied().unwrap_or(all).min(all);
        from..self.starts.get(chapter + 1).copied().unwrap_or(all).clamp(from, all)
    }

    /// The paragraphs a stretch of a chapter's text is in, with what of each.
    fn in_paragraphs(&self, chapter: usize, range: Range<usize>, cx: &App) -> Vec<(BlockId, Range<usize>)> {
        let blocks = &self.view.read(cx).editor.doc.blocks;
        let paragraphs = self.paragraphs_of(chapter);
        let (from, to) = (paragraphs.start, paragraphs.end.min(blocks.len()));
        let base = self.begins.get(from).copied().unwrap_or_default();
        // The last paragraph that begins before the stretch does, and on from there.
        let first = from + self.begins[from..to.max(from)].partition_point(|b| b - base <= range.start);
        let mut out = Vec::new();
        for ix in first.saturating_sub(1).max(from)..to {
            let (at, b) = (self.begins[ix] - base, &blocks[ix]);
            if at >= range.end {
                break;
            }
            let (start, end) = (range.start.max(at), range.end.min(at + b.inline.len()));
            if start < end {
                out.push((b.id, start - at..end - at));
            }
        }
        out
    }

    /// A chapter's text, its paragraphs one after another with a line break between: what the places of marks count in.
    fn chapter_text(&self, chapter: usize, cx: &App) -> String {
        let blocks = &self.view.read(cx).editor.doc.blocks;
        let paragraphs = self.paragraphs_of(chapter);
        let texts: Vec<&str> = blocks[paragraphs.start.min(blocks.len())..paragraphs.end.min(blocks.len())].iter().map(|b| b.text()).collect();
        texts.join("\n")
    }
}

impl ReaderScreen {
    pub(super) fn read_epub(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.problem = None;
        let reading = cx.background_executor().spawn(async move { cb_epub::open(&path).map(prepare) });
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

    fn epub_opened(&mut self, ready: Prepared, window: &mut Window, cx: &mut Context<Self>) {
        let Prepared { book, editor, starts, index, folded, begins } = ready;
        let unnamed = self.row.as_ref().is_some_and(|r| r.title.is_none() && r.author.is_none());
        if unnamed && (book.title.is_some() || book.author.is_some()) {
            self.name(book.title.clone(), book.author.clone(), window, cx);
        }
        let prose = cb_ui_kit::families(cx).prose;
        let view = cx.new(|cx| {
            let mut v = RichTextView::with_editor(editor, window, cx);
            v.use_studio_style(prose);
            v.read_only = true;
            v.name = "Text of the book".into();
            v.selection_commands = vec![
                ("Quote in essay".into(), Box::new(QuoteInEssay)),
                ("Mark".into(), Box::new(MarkWords)),
                ("Keep in Common Book".into(), Box::new(KeepInBook)),
                ("Discuss".into(), Box::new(DiscussWords)),
            ];
            // They act on the book, not on its text, so they are offered though the text can only be read.
            v.reading_commands = true;
            v
        });
        let look = crate::essay_look::follow(&view, cx);
        let moved = cx.observe(&view, |this, _, cx| {
            this.epub_moved(cx);
            cx.notify();
        });
        let (chapter, place) = self.row.as_ref().map(|r| (r.page, r.place)).unwrap_or_default();
        let chapter = (chapter as usize).min(starts.len().saturating_sub(1));
        self.epub = Some(Epub {
            book: Arc::new(book),
            view: view.clone(),
            starts,
            index,
            folded,
            begins,
            astray: HashSet::new(),
            finding: None,
            stored: (chapter as u32, place),
            leaving: None,
            _subs: vec![look, moved],
        });
        self.place_marks(cx);
        self.underline_marks(cx);
        // Opened to show where a quotation in the essay was taken from: there, not where one left off.
        if let Some(asked) = self.quoted.take()
            && self.show_quoted_epub(&asked.words, cx)
        {
            return;
        }
        let top = self.epub.as_ref().map(|e| e.starts[chapter] as f32 + place.max(0.)).unwrap_or_default();
        let first = self.epub.as_ref().map(|e| e.starts[chapter]).unwrap_or_default();
        // Where the chapter's first paragraph begins in the whole text, as its paragraphs one after another with one
        // byte between.
        let caret = self.epub.as_ref().and_then(|e| e.begins.get(first).copied()).unwrap_or_default();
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
        if mark.page as usize >= e.starts.len() || e.astray.contains(&mark.id) {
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

    /// A mark is kept as a place in the text of its chapter. If the book was replaced, or its words are read a little
    /// differently now, that place may no longer hold the mark's words: they are looked for near it, then in the
    /// whole chapter, and the mark is put where they are. A mark whose words are nowhere in its chapter is kept, but
    /// nothing is underlined for it: other words would be.
    fn place_marks(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &mut self.epub else { return };
        let mut texts: HashMap<usize, String> = HashMap::new();
        for m in &mut self.marks {
            let chapter = m.page as usize;
            // Marks of the time before their words were kept cannot be checked.
            if chapter >= e.starts.len() || m.words.is_empty() {
                continue;
            }
            let text = texts.entry(chapter).or_insert_with(|| e.chapter_text(chapter, cx));
            if text.get(m.start as usize..m.end as usize) == Some(m.words.as_str()) {
                continue;
            }
            match found_again(text, &m.words, m.start as usize) {
                Some(at) => (m.start, m.end) = (at as u32, (at + m.words.len()) as u32),
                None => {
                    e.astray.insert(m.id);
                }
            }
        }
    }

    /// The marks of the book have a quiet line under them.
    fn underline_marks(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.epub else { return };
        let lines: Vec<_> = self
            .marks
            .iter()
            .filter(|m| (m.page as usize) < e.starts.len() && !e.astray.contains(&m.id))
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
        let mut parts: Vec<(usize, Range<usize>)> = Vec::new();
        let mut place = None;
        for (id, range) in v.editor.selected_ranges() {
            let Some(&ix) = e.index.get(&id) else { continue };
            if range.is_empty() {
                continue;
            }
            let chapter = e.chapter_of(ix);
            place.get_or_insert_with(|| e.book.place_name(chapter, ix - e.starts[chapter]));
            let base = e.offset_in_chapter(ix);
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
        self.mark_epub(&passage, window, cx);
        cx.notify();
        // The words go in all the same if it can't be cited, with where they are from in plain words.
        let plain = quotation(&passage.words, &source_of(&row, &passage.place));
        cx.spawn_in(window, async move |_, cx| insert_cited(essay, row.id, passage.place, passage.words, plain, cx).await).detach();
    }

    fn mark_selected_epub(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(passage) = self.epub_passage(cx) {
            self.mark_epub(&passage, window, cx);
        }
    }

    /// Keeps the selected words as a quotation in the Common Book, with the book and chapter.
    pub fn keep_epub_as_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(p), Some(row)) = (self.epub_passage(cx), self.row.as_ref()) else { return };
        let source = NoteSource { author: row.author.clone(), work: row.name(), year: None };
        let kept = cb_ui_kit::core(cx).capture(Capture {
            id: EntryId::new(),
            text: p.words,
            origin: EntryOrigin::QuickCapture,
            kind_hint: Some((EntryKind::Quote, Provenance::User)),
            author: source.author.clone(),
            work: Some(source.work.clone()),
            locator: Some(p.place.clone()),
            user_source: Some(format!("{}, {}", source.line(), p.place)),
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
        cx.notify();
    }

    /// Begins a dialogue about the selected words.
    pub fn discuss_epub(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(p), Some(row)) = (self.epub_passage(cx), self.row.as_ref()) else { return };
        let author = row.author.as_deref().map(|a| format!("{a}, ")).unwrap_or_default();
        let text = format!("\u{201c}{}\u{201d}\n\n{author}{}, {}", p.words, row.name(), p.place);
        start_and_open(Seed::Text(text), None, |_, _| {}, window, cx);
    }

    /// Marks the words in the book, in each of their chapters, unless they are marked already.
    fn mark_epub(&mut self, passage: &Passage, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = &self.epub else { return };
        let mut new = Vec::new();
        for (chapter, range) in &passage.parts {
            let (on, start, end) = (*chapter as u32, range.start as u32, range.end as u32);
            if self.marks.iter().any(|m| m.page == on && m.start <= start && end <= m.end && !e.astray.contains(&m.id)) {
                continue;
            }
            let blocks = &e.view.read(cx).editor.doc.blocks;
            let within = e.in_paragraphs(*chapter, range.clone(), cx);
            let words: Vec<&str> =
                within.iter().filter_map(|(id, r)| e.index.get(id).map(|&ix| &blocks[ix].inline.text[r.clone()])).collect();
            let first = within.first().and_then(|(id, _)| e.index.get(id).copied());
            let ix = first.unwrap_or(e.starts[*chapter]).max(e.starts[*chapter]);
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
        let ix = *e.index.get(&caret.head.block)?;
        let chapter = e.chapter_of(ix) as u32;
        let at = (e.offset_in_chapter(ix) + caret.head.offset) as u32;
        let here = |m: &&BookMark| m.page == chapter && m.start <= at && at <= m.end && !e.astray.contains(&m.id);
        self.marks.iter().rev().find(here).map(|m| m.id)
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
            e.finding =
                Some(Finding { input, hits: Vec::new(), at: None, more: false, sought: String::new(), looking: None, _sub: sub });
        }
        if let Some(f) = &e.finding {
            let input = f.input.clone();
            input.update(cx, |i, cx| i.focus(window, cx));
        }
        cx.notify();
    }

    /// Looks for the words in the whole book, once one stops typing a moment, away from the window. Capitals do not
    /// count.
    fn search_epub(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &mut self.epub else { return };
        let Some(wanted) = e.finding.as_ref().map(|f| f.input.read(cx).value().trim().to_owned()) else { return };
        // The first one from where one is on is shown: from the one shown now while it is still in the window, as
        // letters are typed, else from the top of the window. Never from the beginning of the book, however many places
        // there are before. Letters typed before the words found, or in place of them, may begin a little before them:
        // so from as far back as the words now wanted could reach and still take them in, within their paragraph.
        let in_window = |id: &BlockId| e.view.read(cx).shared.borrow().visible.iter().any(|v| v.id == *id);
        let shown = e.finding.as_ref().and_then(|f| f.hits.get(f.at?)).filter(|(id, _)| in_window(id));
        let shown = shown.and_then(|hit| Some((e.place_in_folded(hit)?, hit.1.start)));
        let top = e.begins.get(e.top(cx) as usize).copied().unwrap_or_default();
        let from = shown.map_or(top, |(r, in_paragraph)| {
            let mut from = r.end.saturating_sub(wanted.len()).max(r.start - in_paragraph).min(r.start);
            while !e.folded.is_char_boundary(from) {
                from -= 1;
            }
            from
        });
        let Some(f) = &mut e.finding else { return };
        // What was being looked for before is not wanted any more.
        f.looking = None;
        if wanted.is_empty() {
            return self.found_epub(wanted, Found::default(), true, cx);
        }
        self.look_epub(wanted, from, true, Some(TYPED), cx);
    }

    /// Looks for the words in the whole book from a place in its words for finding, away from the window, after a
    /// pause if one is given.
    fn look_epub(&mut self, wanted: String, from: usize, forward: bool, after: Option<Duration>, cx: &mut Context<Self>) {
        let Some(e) = &mut self.epub else { return };
        let (folded, begins) = (e.folded.clone(), e.begins.clone());
        let Some(f) = &mut e.finding else { return };
        f.looking = Some(cx.spawn(async move |this, cx| {
            if let Some(after) = after {
                cx.background_executor().timer(after).await;
            }
            let sought = wanted.clone();
            let found = cx.background_executor().spawn(async move { find_in(&folded, &begins, &sought, from, forward) });
            let found = found.await;
            this.update(cx, |this, cx| this.found_epub(wanted, found, forward, cx)).ok();
        }));
        cx.notify();
    }

    /// The words were looked for: what was found is lit, and the first from where one is is chosen (the last, if
    /// one went back).
    fn found_epub(&mut self, wanted: String, found: Found, forward: bool, cx: &mut Context<Self>) {
        let Some(e) = &mut self.epub else { return };
        let Some(f) = &mut e.finding else { return };
        // Other words were typed meanwhile: these are not for them.
        if f.input.read(cx).value().trim() != wanted {
            return;
        }
        let blocks = &e.view.read(cx).editor.doc.blocks;
        let hits: Vec<_> = found.hits.into_iter().filter_map(|(ix, r)| blocks.get(ix).map(|b| (b.id, r))).collect();
        f.at = (!hits.is_empty()).then(|| if forward { 0 } else { hits.len() - 1 });
        f.hits = hits.clone();
        f.more = found.more;
        f.sought = wanted;
        f.looking = None;
        e.view.update(cx, |v, cx| {
            v.highlights = hits;
            cx.notify();
        });
        self.show_found_epub(cx);
        cx.notify();
    }

    fn next_found_epub(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(e) = self.epub.as_ref() else { return };
        // While the book is being looked through, what it finds is chosen when it comes.
        let Some(f) = e.finding.as_ref().filter(|f| !f.hits.is_empty() && f.looking.is_none()) else { return };
        let many = f.hits.len();
        // Past the places found, while the book has more: it is looked through again from the last (or the first).
        let beyond = match (f.at, forward) {
            (Some(at), true) if f.more && at + 1 == many => f.hits.last(),
            (Some(0), false) if f.more => f.hits.first(),
            _ => None,
        };
        if let Some(place) = beyond.and_then(|hit| e.place_in_folded(hit)) {
            let from = if forward { place.end } else { place.start };
            let wanted = f.sought.clone();
            return self.look_epub(wanted, from, forward, None, cx);
        }
        let Some(f) = self.epub.as_mut().and_then(|e| e.finding.as_mut()) else { return };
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
            .on_action(cx.listener(|this, _: &KeepInBook, window, cx| this.keep_epub_as_note(window, cx)))
            .on_action(cx.listener(|this, _: &DiscussWords, window, cx| this.discuss_epub(window, cx)))
            .on_action(cx.listener(|this, _: &CopyWords, _, cx| this.copy_epub(cx)))
            .on_action(cx.listener(|this, _: &LeaveBar, window, cx| this.leave_bar_epub(window, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom_epub(Some(1.1), cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom_epub(Some(1. / 1.1), cx)))
            .on_action(cx.listener(|this, _: &FitWidth, _, cx| this.zoom_epub(None, cx)))
            .on_action(cx.listener(|this, _: &NameTheBook, window, cx| this.ask_for_names(window, cx)))
            .child(self.render_epub_bar(width, cx))
            .children(self.render_epub_finding(cx))
            .children(self.render_naming(cx))
            .child(body)
            .into_any_element()
    }

    fn render_epub_bar(&self, width: f32, cx: &mut Context<Self>) -> Div {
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
        // On a narrow page Keep and Discuss would push the last buttons out of it. A right click has them too.
        let roomy = selected && width >= NARROW;
        let quote = selected.then(|| {
            Button::new("quote-in-essay").label("Quote in essay").small().primary().on_click(cx.listener(
                |this: &mut Self, _, window, cx| this.quote_epub(window, cx),
            ))
        });
        let mark = selected.then(|| {
            Button::new("mark-words").label("Mark").small().ghost().on_click(cx.listener(
                |this: &mut Self, _, window, cx| this.mark_selected_epub(window, cx),
            ))
        });
        let keep = roomy.then(|| {
            Button::new("keep-epub-words")
                .label("Keep")
                .tooltip("Keep in Common Book")
                .small()
                .ghost()
                .on_click(cx.listener(|this: &mut Self, _, window, cx| this.keep_epub_as_note(window, cx)))
        });
        let discuss = roomy.then(|| {
            Button::new("discuss-epub-words")
                .label("Discuss")
                .small()
                .ghost()
                .on_click(cx.listener(|this: &mut Self, _, window, cx| this.discuss_epub(window, cx)))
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
            .children(mark)
            .children(keep)
            .children(discuss)
            .children(unmark)
            .children(contents)
            .child(icon("find-in-book", IconName::Search, "Find").on_click(cx.listener(|this, _, window, cx| this.find_epub(window, cx))))
            .child(more)
    }

    fn render_epub_finding(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let f = self.epub.as_ref()?.finding.as_ref()?;
        let button = |id: &'static str, glyph: IconName, name: &'static str| shell::icon_button(id, glyph, 26., colors::TEXT_NAV, name);
        let typed = f.input.read(cx).value().trim().to_owned();
        let nothing = (!typed.is_empty() && f.sought == typed && f.hits.is_empty())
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
        let sizes: Vec<usize> = book.chapters.iter().map(|c| c.blocks.len()).collect();
        let ready = prepare(book);
        let mut at = 0;
        let starts: Vec<usize> = sizes
            .iter()
            .map(|n| {
                at += n;
                at - n
            })
            .collect();
        assert_eq!(ready.starts, starts);
        assert_eq!((ready.editor.doc.blocks.len(), ready.begins.len(), ready.index.len()), (at, at, at));
        let texts: Vec<&str> = ready.editor.doc.blocks.iter().map(|b| b.text()).collect();
        assert_eq!(ready.folded.len(), texts.join("\n").len(), "small letters take the same room");
    }

    fn span(text: &str, italic: bool) -> cb_epub::Span {
        cb_epub::Span { text: text.to_owned(), italic }
    }

    /// The paragraph a line of Markdown is read as, and whether these bytes of it are in italics.
    fn read(spans: Vec<cb_epub::Span>, italic: Range<usize>) -> (String, bool) {
        let markdown = line(&cb_epub::Block { kind: Kind::Paragraph, spans });
        let editor = cb_richtext::Editor::from_markdown(&markdown);
        let inline = &editor.doc.blocks[0].inline;
        (inline.text.clone(), inline.all_have(italic, cb_richtext::Marks::ITALIC))
    }

    #[test]
    fn italics_end_where_they_end_though_a_mark_and_a_letter_follow() {
        assert_eq!(read(vec![span("the ", false), span("word.", true), span("s rest", false)], 4..8), ("the word.s rest".into(), true));
        assert_eq!(read(vec![span("a", false), span("'tis", true), span(" so", false)], 2..5), ("a'tis so".into(), true));
        assert_eq!(read(vec![span("in ", false), span("Phaedo,", true), span(" he", false)], 3..10), ("in Phaedo, he".into(), true));
        assert_eq!(read(vec![span("x ", false), span("one", true), span("two", true)], 2..8), ("x onetwo".into(), true));
        assert_eq!(read(vec![span("(", false), span("[sic]", true), span(")", false)], 1..6), ("([sic])".into(), true));
    }

    #[test]
    fn italics_do_not_begin_or_end_with_a_space_once_a_mark_is_left_out() {
        // "word" and then "— and so" in italics: the dash and the space stay upright, "and so" is in italics.
        assert_eq!(read(vec![span("word", false), span("\u{2014} and so", true), span(" on", false)], 8..14), ("word\u{2014} and so on".into(), true));
        assert_eq!(read(vec![span("so far \u{2014}", true), span("word", false)], 0..6), ("so far \u{2014}word".into(), true));
        assert_eq!(read(vec![span("a", false), span(". \u{2018}b\u{2019} .", true), span("c", false)], 3..10), ("a. \u{2018}b\u{2019} .c".into(), true));
    }

    fn folded(texts: &[&str]) -> (String, Vec<usize>) {
        let (mut all, mut begins) = (String::new(), Vec::new());
        for text in texts {
            if !begins.is_empty() {
                all.push('\n');
            }
            begins.push(all.len());
            fold_into(text, &mut all);
        }
        (all, begins)
    }

    #[test]
    fn words_are_found_without_capitals_at_their_own_places() {
        let texts = ["Stra\u{df}e and \u{130}stanbul SOUL", "the Soul is", "so", "ul"];
        let (all, begins) = folded(&texts);
        assert_eq!(all.len(), texts.join("\n").len());
        let Found { hits, more } = find_in(&all, &begins, "soul", begins[1], true);
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert!(!more);
        assert!(hits.iter().all(|(ix, r)| texts[*ix][r.clone()].eq_ignore_ascii_case("soul")));
        assert_eq!(hits[0].0, 1, "the first from the second paragraph on, then round the end");
        let hits = find_in(&all, &begins, "\u{130}STANBUL", 0, true).hits;
        assert_eq!(hits.iter().map(|(ix, r)| &texts[*ix][r.clone()]).collect::<Vec<_>>(), ["\u{130}stanbul"]);
        assert!(find_in(&all, &begins, "STRASSE", 0, true).hits.is_empty());
        assert_eq!(find_in(&all, &begins, "stra\u{df}e", 0, true).hits, [(0, 0..7)]);
    }

    #[test]
    fn a_final_sigma_is_the_same_letter() {
        let texts = ["\u{3b7} \u{3bf}\u{3b4}\u{3bf}\u{3c2} \u{3ba}\u{3b1}\u{3b9}", "\u{39f}\u{394}\u{39f}\u{3a3}"];
        let (all, begins) = folded(&texts);
        assert_eq!(all.len(), texts.join("\n").len());
        // "ΟΔΟΣ" finds "οδος", and "οδος" finds "ΟΔΟΣ".
        let hits = find_in(&all, &begins, texts[1], 0, true).hits;
        assert_eq!(hits.iter().map(|(ix, r)| &texts[*ix][r.clone()]).collect::<Vec<_>>(), ["\u{3bf}\u{3b4}\u{3bf}\u{3c2}", texts[1]]);
        assert_eq!(find_in(&all, &begins, "\u{3bf}\u{3b4}\u{3bf}\u{3c2}", 0, true).hits.len(), 2);
    }

    #[test]
    fn finding_stops_at_so_many_places() {
        let many = "a ".repeat(MOST_FOUND + 100);
        let (all, begins) = folded(&[&many]);
        let found = find_in(&all, &begins, "A", 0, true);
        assert_eq!((found.hits.len(), found.more), (MOST_FOUND, true));
    }

    #[test]
    fn the_next_place_is_found_however_many_come_before() {
        // Many places early in the book, and one where the reader is.
        let early = "the soul ".repeat(MOST_FOUND + 10);
        let texts = [early.as_str(), "nothing here", "the soul is here", "the end"];
        let (all, begins) = folded(&texts);
        let found = find_in(&all, &begins, "soul", begins[1], true);
        assert_eq!(found.hits[0], (2, 4..8), "the next from where one is, not the first in the book");
        assert_eq!(found.hits.len(), MOST_FOUND);
        assert!(found.more);
        // On from the last of those: round the end, to the ones not found before.
        let (ix, r) = found.hits.last().unwrap().clone();
        let on = find_in(&all, &begins, "soul", begins[ix] + r.end, true);
        assert_eq!(on.hits[0], (0, (MOST_FOUND - 1) * 9 + 4..(MOST_FOUND - 1) * 9 + 8));
        assert_eq!(on.hits[11], (2, 4..8), "the 11 left, and round again to the one where the reader is");
        assert_eq!((on.hits.len(), on.more), (MOST_FOUND, true));
        // Back from where the reader is: the one just before is the last.
        let back = find_in(&all, &begins, "soul", begins[2] + 4, false);
        assert_eq!(back.hits.len(), MOST_FOUND);
        assert_eq!(*back.hits.last().unwrap(), (0, (MOST_FOUND + 9) * 9 + 4..(MOST_FOUND + 9) * 9 + 8));
        assert!(back.more);
        // Back from the first place: round the beginning, to the end of the book.
        let back = find_in(&all, &begins, "soul", 4, false);
        assert_eq!(*back.hits.last().unwrap(), (2, 4..8));
        // Few places: all of them, the nearest first.
        let (all, begins) = folded(&["a soul", "b", "c soul"]);
        let found = find_in(&all, &begins, "soul", begins[1], true);
        assert_eq!((found.hits, found.more), (vec![(2, 2..6), (0, 2..6)], false));
        let back = find_in(&all, &begins, "soul", begins[1], false);
        assert_eq!((back.hits, back.more), (vec![(2, 2..6), (0, 2..6)], false));
    }

    #[test]
    fn a_mark_is_found_again_near_where_it_was() {
        let text = format!("The den at first. {} the den is here. {} The den", "x".repeat(5000), "y".repeat(5000));
        assert_eq!(found_again(&text, "The den", 0), Some(0));
        let second = text.find("the den").unwrap();
        assert_eq!(found_again(&text, "the den", second + 40), Some(second));
        let last = text.rfind("The den").unwrap();
        assert_eq!(found_again(&text, "The den", last - 30), Some(last));
        assert_eq!(found_again(&text, "The den", second - 100), Some(0), "nothing near: the nearest in the chapter");
        assert_eq!(found_again(&text, "Thrasymachus", 10), None);
    }
}
