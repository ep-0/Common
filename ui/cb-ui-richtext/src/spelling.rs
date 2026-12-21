//! Spelling in the editor: a quiet line under words the dictionary lacks, and what a right click offers for them.
//!
//! Only paragraphs on screen are checked, on a background thread, a moment after they appear or change. The word under
//! the caret is left alone while it is being typed. Nothing is marked in links, code, citations, capitals, other
//! languages, or a name the text keeps using.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use cb_richtext::{Block, BlockId, Marks};
use cb_spell::Speller;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem, ShowContextMenu};
use gpui_kit::{App, AppContext as _, Context, Entity, MouseButton, MouseDownEvent, Pixels, PlatformInput, Point, Task, Window, point, px};

use crate::{CopySelection, CutSelection, PasteClipboard, Position, RichTextEvent, RichTextView, Selection};

/// How long a change rests before its paragraph is checked.
const REST: Duration = Duration::from_millis(150);
/// How often a text has to use a name, not counting the beginnings of sentences, before it is taken for one.
const NAME_AFTER: usize = 3;
/// Corrections offered.
const SUGGESTIONS: usize = 5;

/// The dictionary all essays share. Cloning it is cheap.
#[derive(Clone)]
pub struct Dictionary {
    speller: Arc<Speller>,
    /// Goes up with every word added, so that each essay looks again.
    learned: Arc<AtomicU64>,
}

impl Dictionary {
    /// Reads the dictionary at `files` (.aff, .dic), or the one that comes with the app, and the person's own words.
    /// Takes a moment: for a background thread.
    pub fn load(files: Option<(PathBuf, PathBuf)>, own_words: PathBuf) -> Result<Self, String> {
        let speller = match files {
            Some((aff, dic)) => Speller::load_paths(&aff, &dic, own_words),
            None => Speller::load_bundled(own_words),
        };
        let speller = speller.map_err(|e| e.to_string())?;
        Ok(Self { speller: Arc::new(speller), learned: Arc::default() })
    }

    /// Whether the word, as it is written, is one the dictionary or the person has.
    pub fn knows(&self, word: &str) -> bool {
        self.speller.knows(word)
    }
}

/// A word the dictionary lacks.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Wrong {
    range: Range<usize>,
    /// As it is learned and ignored: without its possessive.
    word: Arc<str>,
}

struct Checked {
    rev: u64,
    learned: u64,
    text: String,
    wrong: Vec<Wrong>,
}

/// The spelling of one essay.
pub(crate) struct Spelling {
    dictionary: Dictionary,
    checked: HashMap<BlockId, Checked>,
    /// Capitalized words this text uses as names.
    names: HashSet<Arc<str>>,
    suggestions: HashMap<String, Vec<String>>,
    /// Paragraphs checked so far.
    checks: usize,
    task: Option<Task<()>>,
    suggesting: Option<Task<()>>,
}

/// A paragraph to check, with the parts of it that are no prose.
struct Job {
    id: BlockId,
    rev: u64,
    text: String,
    skip: Vec<Range<usize>>,
}

impl RichTextView {
    /// Marks misspelled words from now on; `None` stops it.
    pub fn set_dictionary(&mut self, dictionary: Option<Dictionary>, cx: &mut Context<Self>) {
        self.spelling = dictionary.map(|dictionary| Spelling {
            dictionary,
            checked: HashMap::new(),
            names: HashSet::new(),
            suggestions: HashMap::new(),
            checks: 0,
            task: None,
            suggesting: None,
        });
        cx.notify();
    }

    pub fn has_dictionary(&self) -> bool {
        self.spelling.is_some()
    }

    /// Leaves these words alone in this essay.
    pub fn ignore_words(&mut self, words: impl IntoIterator<Item = String>, cx: &mut Context<Self>) {
        self.ignored_words.extend(words);
        cx.notify();
    }

    /// The words left alone in this essay.
    pub fn ignored_words(&self) -> impl Iterator<Item = &String> {
        self.ignored_words.iter()
    }

    /// The words marked in the paragraphs on screen, in order (tests).
    pub fn marked_words(&self) -> Vec<String> {
        let visible: Vec<usize> = self.shared.borrow().visible.iter().map(|v| v.ix).collect();
        let blocks = visible.into_iter().filter_map(|ix| self.editor.doc.blocks.get(ix));
        blocks.flat_map(|b| self.misspelled(b).into_iter().map(|r| b.inline.text[r].to_owned())).collect()
    }

    /// How many paragraphs were checked so far (tests).
    pub fn paragraphs_checked(&self) -> usize {
        self.spelling.as_ref().map_or(0, |s| s.checks)
    }

    /// Forgets what was found: the whole text was replaced.
    pub(crate) fn forget_spelling(&mut self) {
        if let Some(s) = &mut self.spelling {
            s.checked.clear();
            s.names.clear();
            s.task = None;
        }
    }

    /// The misspelled words of `block`, for drawing: as last found, moved along with what was typed since, without the
    /// word that is being typed.
    pub(crate) fn misspelled(&self, block: &Block) -> Vec<Range<usize>> {
        let Some(s) = &self.spelling else { return Vec::new() };
        let Some(checked) = s.checked.get(&block.id).filter(|c| !c.wrong.is_empty()) else { return Vec::new() };
        let marked = checked.wrong.iter().filter(|w| !self.ignored_words.contains(&*w.word) && !s.names.contains(&w.word));
        let typing = self.typed_at.filter(|p| p.block == block.id && *p == self.editor.selection().head);
        let there = |r: &Range<usize>| !typing.is_some_and(|p| r.start <= p.offset && p.offset <= r.end);
        if checked.rev == block.rev {
            return marked.map(|w| w.range.clone()).filter(there).collect();
        }
        let moved = Moved::between(&checked.text, &block.inline.text);
        marked.filter_map(|w| moved.range(&w.range)).filter(there).collect()
    }

    /// Checks the paragraphs on screen that changed or appeared since, if any. Called after each frame.
    pub(crate) fn check_spelling(&mut self, cx: &mut Context<Self>) {
        if self.spelling.as_ref().is_none_or(|s| s.task.is_some()) || self.unchecked(1).is_empty() {
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            let Ok(Some((dictionary, learned, jobs))) = this.read_with(cx, |v, _| {
                let s = v.spelling.as_ref()?;
                // Read first: a word learned meanwhile makes this check an old one.
                let learned = s.dictionary.learned.load(Ordering::SeqCst);
                Some((s.dictionary.clone(), learned, v.unchecked(usize::MAX)))
            }) else {
                return;
            };
            let found = cx.background_spawn(async move { check(&dictionary.speller, jobs) }).await;
            this.update(cx, |v, cx| v.take_checked(learned, found, cx)).ok();
        });
        if let Some(s) = &mut self.spelling {
            s.task = Some(task);
        }
    }

    /// The first `most` paragraphs on screen whose spelling is not known.
    fn unchecked(&self, most: usize) -> Vec<Job> {
        let Some(s) = &self.spelling else { return Vec::new() };
        // What an input method composes is no word yet.
        if self.marked.is_some() {
            return Vec::new();
        }
        let learned = s.dictionary.learned.load(Ordering::SeqCst);
        let shared = self.shared.borrow();
        let blocks = shared.visible.iter().filter_map(|v| self.editor.doc.blocks.get(v.ix).filter(|b| b.id == v.id));
        blocks
            .filter(|b| b.kind.is_textual())
            .filter(|b| s.checked.get(&b.id).is_none_or(|c| c.rev != b.rev || c.learned != learned))
            .take(most)
            .map(|b| {
                let no_prose = b.inline.spans().filter(|(_, s)| {
                    s.link.is_some() || s.atom.is_some() || s.marks.contains(Marks::CODE)
                });
                let skip = no_prose.map(|(r, _)| r).collect();
                Job { id: b.id, rev: b.rev, text: b.inline.text.clone(), skip }
            })
            .collect()
    }

    fn take_checked(&mut self, learned: u64, found: Vec<(Job, Vec<Wrong>)>, cx: &mut Context<Self>) {
        let Some(s) = &mut self.spelling else { return };
        s.task = None;
        s.checks += found.len();
        let mut asked = HashSet::new();
        for (job, wrong) in found {
            for w in &wrong {
                if !s.names.contains(&w.word)
                    && asked.insert(w.word.clone())
                    && is_name(&w.word, self.editor.doc.blocks.iter().map(|b| b.inline.text.as_str()))
                {
                    s.names.insert(w.word.clone());
                }
            }
            s.checked.insert(job.id, Checked { rev: job.rev, learned, text: job.text, wrong });
        }
        if s.checked.len() > 2 * self.editor.doc.blocks.len() + 64 {
            let live: HashSet<BlockId> = self.editor.doc.blocks.iter().map(|b| b.id).collect();
            s.checked.retain(|id, _| live.contains(id));
        }
        cx.notify();
    }

    /// The marked word the caret is in or next to.
    fn misspelled_at_caret(&self) -> Option<(BlockId, Range<usize>)> {
        let head = self.editor.selection().head;
        let block = self.editor.doc.block(head.block)?;
        let range = self.misspelled(block).into_iter().find(|r| r.start <= head.offset && head.offset <= r.end)?;
        Some((head.block, range))
    }

    fn word_of(&self, (block, range): &(BlockId, Range<usize>)) -> Option<String> {
        Some(self.editor.doc.block(*block)?.inline.text.get(range.clone())?.to_owned())
    }

    /// A press of the right button at `at`: the caret goes there unless the press is on the selection. True when the
    /// menu can open at once; else it opens when the corrections for the word are there.
    pub(crate) fn right_mouse_down(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some((block, offset, affinity)) = self.shared.borrow().hit_test(at) else { return true };
        let inside = self.editor.selected_ranges().iter().any(|(id, r)| *id == block && r.start <= offset && offset <= r.end);
        if self.editor.selection().is_collapsed() || !inside {
            self.commit_composition();
            self.editor.set_selection(Selection::caret(Position { block, offset }));
            self.affinity = affinity;
            self.typed_at = None;
            window.invalidate_character_coordinates();
            cx.emit(RichTextEvent::SelectionChanged);
            cx.notify();
        }
        window.focus(&self.focus, cx);
        let Some(word) = self.misspelled_at_caret().and_then(|w| self.word_of(&w)) else { return true };
        let locked = self.locked();
        let Some(s) = &mut self.spelling else { return true };
        if s.suggestions.contains_key(&word) || locked {
            return true;
        }
        let speller = s.dictionary.speller.clone();
        let asked = word.clone();
        let found = cx.background_spawn(async move {
            let mut found = speller.suggest(&asked);
            found.truncate(SUGGESTIONS);
            found
        });
        s.suggesting = Some(cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            this.update(cx, |v, _| {
                if let Some(s) = &mut v.spelling {
                    s.suggestions.insert(word, found);
                }
            })
            .ok();
            cx.update(|window, cx| press_right(at, window, cx)).ok();
        }));
        false
    }

    /// Opens the menu at the caret: Shift+F10, or the menu key.
    pub(crate) fn show_menu(&mut self, _: &ShowContextMenu, window: &mut Window, cx: &mut Context<Self>) {
        self.typed_at = None;
        match self.caret_point() {
            Some(at) => window.defer(cx, move |window, cx| press_right(at, window, cx)),
            None => cx.propagate(),
        }
    }

    /// The middle of the caret, when it is on screen.
    fn caret_point(&self) -> Option<Point<Pixels>> {
        let head = self.editor.selection().head;
        let shared = self.shared.borrow();
        let placed = shared.placed(head.block)?;
        let l = &placed.layout;
        let p = placed.origin + l.text_origin + l.position(head.offset, self.affinity);
        let at = point(p.x, p.y + l.m.line_height / 2.);
        shared.bounds.filter(|b| b.contains(&at)).map(|_| at)
    }

    /// What a right click offers: corrections for a misspelled word, and cut, copy and paste.
    pub(crate) fn menu(view: &Entity<Self>, menu: PopupMenu, cx: &App) -> PopupMenu {
        let v = view.read(cx);
        let on = |f: fn(&mut Self, &str, &mut Window, &mut Context<Self>), with: String| {
            let view = view.downgrade();
            move |_: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
                view.update(cx, |v, cx| f(v, &with, window, cx)).ok();
            }
        };
        let mut menu = menu;
        let wrong = v.misspelled_at_caret().filter(|_| !v.locked()).and_then(|w| v.word_of(&w));
        if let Some((word, s)) = wrong.zip(v.spelling.as_ref()) {
            let found = s.suggestions.get(&word).map(Vec::as_slice).unwrap_or_default();
            if found.is_empty() {
                menu = menu.item(PopupMenuItem::new("No suggestions").disabled(true));
            }
            for correction in found {
                menu = menu.item(PopupMenuItem::new(correction.clone()).on_click(on(Self::correct, correction.clone())));
            }
            menu = menu
                .separator()
                .item(PopupMenuItem::new("Add to dictionary").on_click(on(Self::learn, word.clone())))
                .item(PopupMenuItem::new("Ignore here").on_click(on(Self::ignore_here, word)))
                .separator();
        }
        let selected = !v.editor.selection().is_collapsed();
        let mut menu = menu
            .menu_with_enable("Cut", Box::new(CutSelection), selected && !v.locked())
            .menu_with_enable("Copy", Box::new(CopySelection), selected)
            .menu_with_enable("Paste", Box::new(PasteClipboard), !v.locked());
        if selected && (!v.locked() || v.reading_commands) && !v.selection_commands.is_empty() {
            menu = menu.separator();
            for (label, action) in &v.selection_commands {
                menu = menu.menu(label.clone(), action.boxed_clone());
            }
        }
        if !v.is_essay {
            return menu;
        }
        menu = menu.separator();
        // A quotation taken from a book read beside the essay, or its footnote: the screen opens the book there.
        let book = v.editor.note_near_caret().is_some_and(|(label, ..)| cb_text::cite::label_keys(&label).any(cb_text::cite::is_book_key));
        if book {
            menu = menu.menu("Open the book at this page", Box::new(crate::OpenCitedBook));
        }
        if !v.locked() {
            menu = menu.menu("Mark a gap", Box::new(crate::MarkGap));
        }
        match v.editor.word_to_follow() {
            Some(word) => menu.menu(format!("Follow \u{201c}{}\u{201d}", shortened(&word)), Box::new(crate::FollowWord)),
            None => menu,
        }
    }

    /// Puts `correction` in place of the marked word at the caret, in its formatting. One undo step.
    fn correct(&mut self, correction: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.misspelled_at_caret().filter(|_| !self.locked()) else { return };
        self.commit_composition();
        self.editor.replace_match(at, correction, Instant::now());
        self.edited(window, cx);
        self.typed_at = None;
    }

    /// Adds `word` to the person's own dictionary, for every essay.
    fn learn(&mut self, word: &str, _: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.spelling else { return };
        let (dictionary, word) = (s.dictionary.clone(), stem(word).to_owned());
        cx.spawn(async move |this, cx| {
            let (dict, w) = (dictionary.clone(), word.clone());
            let learned = cx.background_spawn(async move { dict.speller.learn(&w) }).await;
            dictionary.learned.fetch_add(1, Ordering::SeqCst);
            this.update(cx, |_, cx| {
                cx.emit(match learned {
                    Ok(()) => RichTextEvent::WordLearned(word),
                    Err(e) => RichTextEvent::WordNotLearned(word, e.to_string()),
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn ignore_here(&mut self, word: &str, _: &mut Window, cx: &mut Context<Self>) {
        let word = stem(word).to_owned();
        self.ignore_words([word.clone()], cx);
        cx.emit(RichTextEvent::WordIgnored(word));
    }
}

/// So much of `word` as a menu has room for.
fn shortened(word: &str) -> String {
    if word.chars().count() <= 28 {
        return word.to_owned();
    }
    format!("{}\u{2026}", word.chars().take(27).collect::<String>().trim_end())
}

/// Presses the right mouse button at `at`.
fn press_right(at: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let press = MouseDownEvent { button: MouseButton::Right, position: at, click_count: 1, ..MouseDownEvent::default() };
    window.dispatch_event(PlatformInput::MouseDown(press), cx);
}

/// Checks paragraphs (on a background thread).
fn check(speller: &Speller, jobs: Vec<Job>) -> Vec<(Job, Vec<Wrong>)> {
    let with_wrong = |job: Job| {
        let wrong = wrong_words(speller, &job.text, &job.skip);
        (job, wrong)
    };
    jobs.into_iter().map(with_wrong).collect()
}

/// The words of `text` to mark: those the dictionary lacks, outside `skip`.
fn wrong_words(speller: &Speller, text: &str, skip: &[Range<usize>]) -> Vec<Wrong> {
    let found = speller.check_paragraph(text);
    if found.is_empty() {
        return Vec::new();
    }
    let foreign = cb_text::foreign::foreign_parts(text, "en");
    let left_alone = |r: &Range<usize>| skip.iter().chain(&foreign).any(|s| s.start < r.end && r.start < s.end);
    found
        .iter()
        .filter(|r| !left_alone(r) && !is_special(&text[(*r).clone()]))
        .map(|r| Wrong { range: r.clone(), word: stem(&text[r.clone()]).into() })
        .collect()
}

/// Capitals ("NATO"), and letters English has no use for ("\u{e9}lan", "\u{3bb}\u{3cc}\u{3b3}\u{3bf}\u{3c2}").
fn is_special(word: &str) -> bool {
    word.chars().any(|c| c.is_alphabetic() && !c.is_ascii()) || !stem(word).chars().any(char::is_lowercase)
}

/// `word` without its possessive.
fn stem(word: &str) -> &str {
    word.strip_suffix("'s").or_else(|| word.strip_suffix("\u{2019}s")).unwrap_or(word)
}

/// Whether the text keeps using `word` as a name: with a capital, also where no sentence begins.
fn is_name<'a>(word: &str, texts: impl Iterator<Item = &'a str>) -> bool {
    if !word.starts_with(char::is_uppercase) {
        return false;
    }
    let mid_sentence = |text: &str, at: usize| {
        let before = text[..at].trim_end_matches(|c: char| c.is_whitespace() || "\"'\u{201c}\u{2018}(".contains(c));
        before.chars().next_back().is_some_and(|c| !".!?:".contains(c))
    };
    let whole = |text: &str, at: usize| {
        !text[..at].ends_with(char::is_alphanumeric) && !text[at + word.len()..].starts_with(char::is_alphanumeric)
    };
    let uses = texts.flat_map(|t| t.match_indices(word).filter(move |(at, _)| whole(t, *at) && mid_sentence(t, *at)));
    uses.take(NAME_AFTER).count() == NAME_AFTER
}

/// What stayed of a text that was changed in one place: its beginning and its end.
struct Moved<'a> {
    to: &'a str,
    from_len: usize,
    start: usize,
    end: usize,
}

impl<'a> Moved<'a> {
    fn between(from: &str, to: &'a str) -> Self {
        let (a, b) = (from.as_bytes(), to.as_bytes());
        let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let most = a.len().min(b.len()) - start;
        let end = a.iter().rev().zip(b.iter().rev()).take(most).take_while(|(x, y)| x == y).count();
        Self { to, from_len: from.len(), start, end }
    }

    /// Where the word at `r` is now; `None` if it is not what it was.
    fn range(&self, r: &Range<usize>) -> Option<Range<usize>> {
        let to = if r.end <= self.start {
            r.clone()
        } else if r.start >= self.from_len - self.end {
            let moved = |at: usize| at + self.to.len() - self.from_len;
            moved(r.start)..moved(r.end)
        } else {
            return None;
        };
        // Letters typed right before or after it make another word of it.
        let (before, after) = (self.to.get(..to.start)?, self.to.get(to.end..)?);
        let joined = before.ends_with(char::is_alphanumeric) || after.starts_with(char::is_alphanumeric);
        (!joined).then_some(to)
    }
}

/// The distance from the middle of a line down to the line under a word, for a letter size.
pub(crate) fn line_below(font_size: Pixels) -> Pixels {
    (font_size * 0.45).max(px(5.))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speller() -> Speller {
        Speller::load_bundled(std::path::PathBuf::new()).expect("the dictionary loads")
    }

    fn marked(speller: &Speller, text: &str) -> Vec<String> {
        wrong_words(speller, text, &[]).into_iter().map(|w| text[w.range].to_owned()).collect()
    }

    #[test]
    fn only_real_mistakes_are_marked() {
        let s = speller();
        assert_eq!(marked(&s, "Teh haecceity of a thign."), ["Teh", "thign"]);
        assert!(marked(&s, "NATO, the SEP and WWII; élan, λόγος and the Übermensch.").is_empty());
        assert!(marked(&s, "Die Sprache ist das Haus des Seins, und in ihrer Behausung wohnt der Mensch.").is_empty());
        let german = "He says \u{201c}das Nichts nichtet und das ist nicht nichts\u{201d} and menas it.";
        assert_eq!(marked(&s, german), ["menas"], "a quotation in German, not the English around it");
        let text = "See teh thign";
        let skipped: Vec<_> = wrong_words(&s, text, &[4..7]).into_iter().map(|w| w.range).collect();
        assert_eq!(skipped, [8..13]);
    }

    #[test]
    fn a_name_is_one_the_text_keeps_using() {
        let zorba = ["As Zorbas says, and Zorbas knew", "Zorbas. So did Zorbas"];
        assert!(is_name("Zorbas", zorba.into_iter()));
        assert!(!is_name("Zorbas", zorba.into_iter().take(1)), "twice is not often");
        assert!(!is_name("Recieve", ["Recieve. Recieve! Recieve? \u{201c}Recieve\u{201d}"].into_iter()));
        assert!(!is_name("recieve", ["we recieve, we recieve, we recieve"].into_iter()));
        assert!(!is_name("Art", ["of Artists and Artists and Artists"].into_iter()));
    }

    #[test]
    fn marks_move_with_the_text_until_it_is_checked_again() {
        let moved = |from: &str, to: &str, r: Range<usize>| Moved::between(from, to).range(&r).map(|r| to[r].to_owned());
        assert_eq!(moved("a thign here", "a thign right here", 2..7).as_deref(), Some("thign"));
        assert_eq!(moved("a thign here", "such a thign here", 2..7).as_deref(), Some("thign"));
        assert_eq!(moved("a thign here", "a thigns here", 2..7), None);
        assert_eq!(moved("a thign here", "a thing here", 2..7), None);
        assert_eq!(moved("a thign", "", 2..7), None);
        assert_eq!(moved("é thign é", "é é thign é", 3..8).as_deref(), Some("thign"));
        assert_eq!(moved("thign thign", "thign", 6..11), None);
    }
}
