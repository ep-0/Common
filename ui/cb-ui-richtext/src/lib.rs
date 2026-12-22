//! gpui view layer of the essay editor: an entity that owns an `Editor`, a custom
//! element that lays out and paints visible blocks, the IME input handler, actions and keymap.

mod bars;
mod beside;
mod element;
mod follow;
mod gaps;
pub mod layout;
mod notes;
mod reveal;
mod scroll;
mod spelling;
pub mod toolbar;

pub use bars::BarKind;
pub use beside::{BesideText, Thing, beside_text};
pub use scroll::TextScroll;
pub use spelling::Dictionary;
pub use follow::following_bar;
pub use toolbar::{FormatCommand, ParagraphStyle, ToolbarState, formatting_toolbar};

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::component::menu::ContextMenuExt as _;
use gpui_kit::{
    App, Bounds, ClipboardItem, Context, EntityInputHandler, EventEmitter, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, Pixels, Point, Render, Role, ScrollEvent, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, UTF16Selection, Window, actions, div, point, px, size,
};

use cb_richtext::{Affinity, BlockId, BlockKind, EditIntent, Editor, FindOptions, Marks, Position, Selection, VideoTime, edit::ListChoice};
use layout::{BlockLayout, Palette, Typography, estimate_height, layout_shown};

pub const CONTEXT: &str = "RichText";

actions!(
    richtext,
    [
        MoveLeft, MoveRight, MoveUp, MoveDown, SelectLeft, SelectRight, SelectUp, SelectDown, MoveWordLeft,
        MoveWordRight, MoveLineStart, MoveLineEnd, SelectAll, Backspace, Delete, Enter, LineBreak, Indent, Outdent,
        ToggleBold, ToggleItalic, ToggleUnderline, ToggleStrikethrough, StyleNormal, StyleTitle, StyleHeading1,
        StyleHeading2, StyleHeading3, BulletedList, NumberedList, Checklist, Undo, Redo, ZoomIn, ZoomOut, ZoomReset,
        CopySelection, CutSelection, PasteClipboard, PastePlainText, PasteAsMarkdown, ToggleQuote, EditLink,
        ToggleChecked, Find, FindNext, FindPrevious, Replace, ReplaceAll, CloseBar, MoveDocStart, MoveDocEnd,
        InsertFootnote, TogglePremise, MarkGap, NextGap, FollowWord, FollowedNext, FollowedBefore, OpenFollowed,
        BackFromFollowed, OpenCitedBook
    ]
);

/// Key context of the find / link bar (outside `RichText`, so editor keys do not fire there).
pub const BAR_CONTEXT: &str = "RichTextBar";

/// Key context of the text while a word is followed through it: the keys that write do nothing then.
pub const FOLLOW_CONTEXT: &str = "RichTextFollow";

/// Idle time after the last edit before `RichTextEvent::Idle` (the autosave hook).
pub const IDLE_AFTER: Duration = Duration::from_millis(1500);

/// Prefix of our clipboard metadata: the rest is the Markdown of the copied fragment.
const CLIP_TAG: &str = "cb-richtext/markdown\n";

/// Word-like bindings (Windows). Printable text never has a binding: it arrives through the
/// input handler (WM_CHAR / IME), like every gpui text control.
pub fn keymap() -> Vec<KeyBinding> {
    let c = Some(CONTEXT);
    vec![
        KeyBinding::new("left", MoveLeft, c),
        KeyBinding::new("right", MoveRight, c),
        KeyBinding::new("up", MoveUp, c),
        KeyBinding::new("down", MoveDown, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("shift-up", SelectUp, c),
        KeyBinding::new("shift-down", SelectDown, c),
        KeyBinding::new("ctrl-left", MoveWordLeft, c),
        KeyBinding::new("ctrl-right", MoveWordRight, c),
        KeyBinding::new("home", MoveLineStart, c),
        KeyBinding::new("end", MoveLineEnd, c),
        KeyBinding::new("ctrl-a", SelectAll, c),
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("enter", Enter, c),
        KeyBinding::new("shift-enter", LineBreak, c),
        KeyBinding::new("tab", Indent, c),
        KeyBinding::new("shift-tab", Outdent, c),
        KeyBinding::new("ctrl-b", ToggleBold, c),
        KeyBinding::new("ctrl-i", ToggleItalic, c),
        KeyBinding::new("ctrl-u", ToggleUnderline, c),
        KeyBinding::new("alt-shift-5", ToggleStrikethrough, c),
        KeyBinding::new("ctrl-alt-0", StyleNormal, c),
        KeyBinding::new("ctrl-alt-1", StyleHeading1, c),
        KeyBinding::new("ctrl-alt-2", StyleHeading2, c),
        KeyBinding::new("ctrl-alt-3", StyleHeading3, c),
        KeyBinding::new("ctrl-shift-8", BulletedList, c),
        KeyBinding::new("ctrl-shift-7", NumberedList, c),
        KeyBinding::new("ctrl-shift-9", Checklist, c),
        KeyBinding::new("ctrl-z", Undo, c),
        KeyBinding::new("ctrl-y", Redo, c),
        KeyBinding::new("ctrl-shift-z", Redo, c),
        KeyBinding::new("ctrl-=", ZoomIn, c),
        KeyBinding::new("ctrl--", ZoomOut, c),
        KeyBinding::new("ctrl-0", ZoomReset, c),
        // Menus name the last of them.
        KeyBinding::new("ctrl-insert", CopySelection, c),
        KeyBinding::new("ctrl-c", CopySelection, c),
        KeyBinding::new("shift-delete", CutSelection, c),
        KeyBinding::new("ctrl-x", CutSelection, c),
        KeyBinding::new("shift-insert", PasteClipboard, c),
        KeyBinding::new("ctrl-v", PasteClipboard, c),
        KeyBinding::new("ctrl-shift-v", PastePlainText, c),
        KeyBinding::new("ctrl-alt-shift-v", PasteAsMarkdown, c),
        KeyBinding::new("ctrl-shift-.", ToggleQuote, c),
        KeyBinding::new("ctrl-k", EditLink, c),
        KeyBinding::new("ctrl-alt-f", InsertFootnote, c),
        KeyBinding::new("ctrl-shift-6", TogglePremise, c),
        KeyBinding::new("ctrl-shift-g", MarkGap, c),
        KeyBinding::new("ctrl-g", NextGap, c),
        KeyBinding::new("ctrl-shift-f", FollowWord, c),
        KeyBinding::new("ctrl-f", Find, c),
        KeyBinding::new("ctrl-h", Replace, c),
        KeyBinding::new("f3", FindNext, c),
        KeyBinding::new("shift-f3", FindPrevious, c),
        KeyBinding::new("ctrl-home", MoveDocStart, c),
        KeyBinding::new("ctrl-end", MoveDocEnd, c),
        KeyBinding::new("escape", CloseBar, Some(BAR_CONTEXT)),
        KeyBinding::new("ctrl-f", Find, Some(BAR_CONTEXT)),
        KeyBinding::new("ctrl-h", Replace, Some(BAR_CONTEXT)),
        KeyBinding::new("ctrl-alt-enter", ReplaceAll, Some(BAR_CONTEXT)),
        KeyBinding::new("f3", FindNext, Some(BAR_CONTEXT)),
        KeyBinding::new("shift-f3", FindPrevious, Some(BAR_CONTEXT)),
        KeyBinding::new("down", FollowedNext, Some(FOLLOW_CONTEXT)),
        KeyBinding::new("f3", FollowedNext, Some(FOLLOW_CONTEXT)),
        KeyBinding::new("up", FollowedBefore, Some(FOLLOW_CONTEXT)),
        KeyBinding::new("shift-f3", FollowedBefore, Some(FOLLOW_CONTEXT)),
        KeyBinding::new("enter", OpenFollowed, Some(FOLLOW_CONTEXT)),
        KeyBinding::new("escape", BackFromFollowed, Some(FOLLOW_CONTEXT)),
        KeyBinding::new("ctrl-f", Find, Some(FOLLOW_CONTEXT)),
        KeyBinding::new("ctrl-g", NextGap, Some(FOLLOW_CONTEXT)),
        KeyBinding::new("ctrl-=", ZoomIn, Some(FOLLOW_CONTEXT)),
        KeyBinding::new("ctrl--", ZoomOut, Some(FOLLOW_CONTEXT)),
        KeyBinding::new("ctrl-0", ZoomReset, Some(FOLLOW_CONTEXT)),
    ]
}

#[derive(Clone, Debug, PartialEq)]
pub enum RichTextEvent {
    /// The document changed. `composing` is true while an IME composition is open (autosave and
    /// the spell checker wait for it to end; the Margin does not re-query on it).
    Changed { composing: bool },
    SelectionChanged,
    /// The text was scrolled by hand.
    Scrolled,
    /// No edit for `IDLE_AFTER` since the last change (never while composing): the autosave hook.
    Idle,
    /// A word was added to the person's dictionary, or could not be and why.
    WordLearned(String),
    WordNotLearned(String, String),
    /// A word is to be left alone in this text.
    WordIgnored(String),
    /// A paragraph became the premise with this number.
    PremiseMade(usize),
    /// What was asked for is not there.
    Nothing(Missing),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// No gap is left in the text.
    Gap,
    /// There is no word at the caret that could be followed.
    Word,
}

/// A block placed in the last frame (window coordinates).
#[derive(Clone)]
pub struct Placed {
    pub id: BlockId,
    pub ix: usize,
    /// Top-left of the block box (column x, block top y).
    pub origin: Point<Pixels>,
    pub layout: Rc<BlockLayout>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollAnchor {
    pub block: BlockId,
    /// Distance from the block's top to the viewport's top edge (>= 0 once normalized).
    pub offset: Pixels,
}

/// How the text is set, beside the colours: what a person chose for all essays.
#[derive(Clone, Debug, PartialEq)]
pub struct PageLook {
    pub font: SharedString,
    /// Of a normal paragraph, at 100% zoom; headings and the rest go with it.
    pub size: f32,
    /// How wide the column is with letters of the normal size. It grows with them.
    pub measure: f32,
}

/// Tells where the video is that someone watches while they write.
pub type Watched = Rc<dyn Fn(&App) -> Option<VideoTime>>;

/// State shared between the entity and its element: layout cache and last-frame geometry.
pub struct Shared {
    pub cache: HashMap<BlockId, Rc<BlockLayout>>,
    pub visible: Vec<Placed>,
    pub bounds: Option<Bounds<Pixels>>,
    pub column_width: Option<Pixels>,
    pub scroll: Option<ScrollAnchor>,
    pub autoscroll: bool,
    /// The same, with the caret in the middle.
    pub centre: bool,
    /// Number of `shape_text` calls, for tests and the bench (cache effectiveness).
    pub shaped: usize,
    pub numbers: notes::Numbers,
    /// The only blocks that show, while a word is followed.
    pub(crate) only: Option<HashSet<BlockId>>,
    /// How much of the text is above the page, how much there is, and where it was asked to go by `TextScroll`.
    pub(crate) reach: scroll::Reach,
}

impl Shared {
    /// Whether a block is left out of the page.
    pub(crate) fn hides(&self, id: BlockId) -> bool {
        self.only.as_ref().is_some_and(|only| !only.contains(&id))
    }

    pub fn layout(&mut self, b: &cb_richtext::Block, width: Pixels, t: &Typography, p: &Palette, window: &Window) -> Rc<BlockLayout> {
        self.layout_dimmed(b, width, t, p, false, window)
    }

    pub(crate) fn layout_dimmed(
        &mut self,
        b: &cb_richtext::Block,
        width: Pixels,
        t: &Typography,
        p: &Palette,
        dimmed: bool,
        window: &Window,
    ) -> Rc<BlockLayout> {
        let (shown, above) = (self.numbers.shown(b), self.numbers.above(b, t));
        if let Some(l) = self.cache.get(&b.id)
            && l.matches(b, width, t.zoom)
            && l.dimmed == dimmed
            && l.above == above
            && shown.as_ref().is_none_or(|s| *s == *l.text)
        {
            return l.clone();
        }
        self.shaped += 1;
        // The stale entry stays alive until the new layout is built, so its shaped pieces are
        // still in gpui's line-layout cache; its segment ends are offered for reuse.
        let prev = self.cache.get(&b.id).filter(|l| l.zoom == t.zoom).cloned();
        let l = Rc::new(layout_shown(b, shown, above, width, t, p, dimmed, window, prev.as_deref(), true));
        self.cache.insert(b.id, l.clone());
        l
    }

    /// Window point -> (block, offset, affinity) using last frame's geometry.
    pub fn hit_test(&self, p: Point<Pixels>) -> Option<(BlockId, usize, Affinity)> {
        let placed = self
            .visible
            .iter()
            .find(|v| p.y < v.origin.y + v.layout.height)
            .or(self.visible.last())?;
        let l = &placed.layout;
        let local = point(p.x - placed.origin.x - l.text_origin.x, p.y - placed.origin.y - l.text_origin.y);
        let (off, aff) = l.hit(local);
        Some((placed.id, off, aff))
    }

    pub fn placed(&self, id: BlockId) -> Option<&Placed> {
        self.visible.iter().find(|v| v.id == id)
    }

    /// Height of a block without shaping it: the cached layout's if current, else an estimate
    /// (scroll anchoring across unshaped blocks, scrollbar).
    pub fn height(&self, b: &cb_richtext::Block, width: Pixels, t: &Typography) -> Pixels {
        if self.hides(b.id) {
            return px(0.);
        }
        match self.cache.get(&b.id) {
            Some(l) if l.matches(b, width, t.zoom) => l.height,
            _ => estimate_height(b, width, t) + self.numbers.above(b, t),
        }
    }
}

pub struct RichTextView {
    pub editor: Editor,
    focus: FocusHandle,
    pub shared: Rc<RefCell<Shared>>,
    pub typography: Typography,
    pub palette: Palette,
    /// The reader's own zoom; `typography.zoom` is this times the app's text size.
    zoom: f32,
    /// The size of a normal paragraph, as a part of the usual one.
    text_size: f32,
    /// Light or dark Studio colours, once `use_studio_style` was called.
    studio: Option<bool>,
    /// What a screen reader calls this text.
    pub name: SharedString,
    goal_x: Option<Pixels>,
    pub affinity: Affinity,
    /// IME composition: the block it lives in and its byte range there. Any selection change
    /// that does not come from the input handler commits it.
    marked: Option<(BlockId, Range<usize>)>,
    selecting: bool,
    pub read_only: bool,
    /// What a right click offers besides cut, copy and paste while something is selected.
    pub selection_commands: Vec<(gpui_kit::SharedString, Box<dyn gpui_kit::Action>)>,
    /// The selection commands act on what is read, not on the text: they are offered also where it can only be read.
    pub reading_commands: bool,
    /// A right click offers to mark a gap and to follow a word: this is a text someone works on.
    pub is_essay: bool,
    /// Straight quotation marks, "--" and "..." become the proper marks while one types.
    pub smart_punctuation: bool,
    /// The line with the caret stays in the middle of the screen while one types and moves by keyboard.
    pub keep_in_middle: bool,
    /// Paragraphs other than the one with the caret are dimmed while writing.
    pub dim_inactive: bool,
    /// Another essay is being written beside this one, which is only read meanwhile: nothing in it is dimmed.
    pub set_aside: bool,
    /// Asked when a paragraph is begun. The paragraph keeps the time it tells.
    pub watched: Option<Watched>,
    /// The margins are at least so wide, for what stands in them. Measured like `page_width`.
    pub least_margin: f32,
    /// Find matches painted under the text (set by the find bar).
    pub highlights: Vec<(BlockId, Range<usize>)>,
    /// Passages with a quiet line under them.
    pub underlined: Vec<(BlockId, Range<usize>)>,
    bar: Option<bars::Bar>,
    following: Option<follow::Following>,
    spelling: Option<spelling::Spelling>,
    /// Words the spell check leaves alone in this text.
    ignored_words: HashSet<String>,
    /// Where the caret was put by typing, until it is moved: that word is not finished.
    typed_at: Option<Position>,
    find_options: FindOptions,
    /// The words last looked for, offered again when the find bar opens.
    last_find: String,
    saved_version: u64,
    /// The whole text as a screen reader is given it, and the document it was made of: made again only when that changed.
    spoken: Option<((u64, usize, usize), SharedString)>,
    idle: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<RichTextEvent> for RichTextView {}

impl Focusable for RichTextView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn to_utf16(s: &str, byte: usize) -> usize {
    s[..byte.min(s.len())].encode_utf16().count()
}

fn from_utf16(s: &str, u: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= u {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

impl RichTextView {
    pub fn new(markdown: &str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_editor(Editor::from_markdown(markdown), window, cx)
    }

    /// A view of a text that was read already, perhaps away from the window (a long book is parsed once, elsewhere).
    pub fn with_editor(editor: Editor, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        // Losing focus commits an open composition (the text stays as composed).
        let blur = cx.on_blur(&focus, window, |this, _window, cx| {
            this.commit_composition();
            cx.notify();
        });
        RichTextView {
            editor,
            focus,
            shared: Rc::new(RefCell::new(Shared {
                cache: HashMap::new(),
                visible: Vec::new(),
                bounds: None,
                column_width: None,
                scroll: None,
                autoscroll: false,
                centre: false,
                shaped: 0,
                numbers: notes::Numbers::default(),
                only: None,
                reach: scroll::Reach::default(),
            })),
            typography: Typography::default(),
            palette: Palette::default(),
            zoom: 1.0,
            text_size: 1.0,
            studio: None,
            name: "Text".into(),
            goal_x: None,
            affinity: Affinity::Downstream,
            marked: None,
            selecting: false,
            read_only: false,
            selection_commands: Vec::new(),
            reading_commands: false,
            is_essay: false,
            smart_punctuation: false,
            keep_in_middle: false,
            dim_inactive: false,
            set_aside: false,
            watched: None,
            least_margin: 0.,
            highlights: Vec::new(),
            underlined: Vec::new(),
            bar: None,
            following: None,
            spelling: None,
            ignored_words: HashSet::new(),
            typed_at: None,
            find_options: FindOptions::default(),
            last_find: String::new(),
            saved_version: 0,
            spoken: None,
            idle: None,
            _subscriptions: vec![blur],
        }
    }

    pub fn markdown(&self) -> String {
        self.editor.to_markdown()
    }

    /// The whole text for a screen reader. It is kept for as long as the document is the same one at the same version:
    /// a book of millions of words is not put together again at every frame.
    fn spoken_text(&mut self) -> SharedString {
        let doc = &self.editor.doc;
        let which = (self.editor.version(), std::sync::Arc::as_ptr(&doc.source) as *const u8 as usize, doc.blocks.len());
        match &self.spoken {
            Some((made, text)) if *made == which => text.clone(),
            _ => {
                let text: SharedString = doc.plain_text().into();
                self.spoken = Some((which, text.clone()));
                text
            }
        }
    }

    pub fn focus_editor(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    /// Insert quote blocks at a stored position without focusing the editor (one undo step).
    pub fn insert_blocks_at(
        &mut self,
        at: Position,
        blocks: Vec<(BlockKind, Vec<cb_richtext::Container>, cb_richtext::Inline)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_composition();
        self.editor.insert_blocks_at(at, blocks, Instant::now());
        self.edited(window, cx);
    }

    /// Insert inline content (citation key, short quote) at a stored position (one undo step).
    pub fn insert_inline_at(&mut self, at: Position, inline: cb_richtext::Inline, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        self.editor.insert_inline_at(at, inline, Instant::now());
        self.edited(window, cx);
    }

    /// Ends an open IME composition, keeping its text, as one undo step.
    pub fn commit_composition(&mut self) {
        self.marked = None;
        self.editor.end_composition();
    }

    fn edited(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Something beside the text put words in: they are to be seen.
        self.stop_following();
        self.goal_x = None;
        self.affinity = Affinity::Downstream;
        self.follow_caret();
        window.invalidate_character_coordinates();
        self.typed_at = Some(self.editor.selection().head);
        self.refresh_find(cx);
        let composing = self.marked.is_some();
        if !composing {
            self.idle = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(IDLE_AFTER).await;
                this.update(cx, |_, cx| cx.emit(RichTextEvent::Idle)).ok();
            }));
        }
        cx.emit(RichTextEvent::Changed { composing });
        cx.notify();
    }

    /// True when the document changed since it was loaded or `mark_saved` was called.
    pub fn is_dirty(&self) -> bool {
        self.editor.version() != self.saved_version
    }

    /// Records the current document as saved (call after a successful save).
    pub fn mark_saved(&mut self) {
        self.saved_version = self.editor.version();
    }

    /// Copies the selection: plain text for other apps plus its Markdown as clipboard metadata.
    pub fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        if self.editor.selection().is_collapsed() {
            return false;
        }
        let text = self.editor.selected_plain();
        let md = self.editor.selection_markdown();
        cx.write_to_clipboard(ClipboardItem::new_string_with_metadata(text, format!("{CLIP_TAG}{md}")));
        true
    }

    pub fn cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() || !self.copy(cx) {
            return;
        }
        self.editor.delete_selection_now(Instant::now());
        self.edited(window, cx);
    }

    /// Pastes the clipboard: our own copies keep their formatting; other text is plain (one
    /// paragraph per line) unless `as_markdown`. `plain` ignores our formatting (Ctrl+Shift+V).
    pub fn paste(&mut self, plain: bool, as_markdown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        let Some(item) = cx.read_from_clipboard() else { return };
        let text = item.text().unwrap_or_default();
        let ours = item.metadata().and_then(|m| m.strip_prefix(CLIP_TAG)).map(str::to_string);
        let now = Instant::now();
        match ours {
            Some(md) if !plain => self.editor.paste_markdown(&md, now),
            _ if as_markdown => self.editor.paste_markdown(&text, now),
            _ => self.editor.paste_plain(&text, now),
        }
        self.edited(window, cx);
    }

    /// Ticks the checkbox when `p` (window coordinates) is on a task item's marker.
    pub fn click_checkbox(&mut self, p: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.locked() {
            return false;
        }
        let hit = {
            let sh = self.shared.borrow();
            sh.visible
                .iter()
                .find(|v| p.y >= v.origin.y && p.y < v.origin.y + v.layout.height)
                .map(|v| (v.id, v.origin + v.layout.text_origin, v.layout.m.line_height))
        };
        let Some((id, to, lh)) = hit else { return false };
        let task = self.editor.doc.block(id).and_then(|b| b.list_item()).is_some_and(|i| i.first && i.checked.is_some());
        let marker = px(layout::ITEM_INDENT * self.typography.zoom);
        if !task || p.x >= to.x || p.x < to.x - marker || p.y < to.y || p.y > to.y + lh {
            return false;
        }
        self.commit_composition();
        if self.editor.toggle_checked_at(id, Instant::now()) {
            self.edited(window, cx);
        }
        true
    }

    /// Headings of the document (Title is level 0), for an outline panel.
    pub fn outline(&self) -> Vec<cb_richtext::OutlineItem> {
        self.editor.doc.outline()
    }

    /// Scrolls `block` to the top and puts the caret at its start (outline navigation).
    pub fn go_to_block(&mut self, block: BlockId, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.doc.block(block).is_none() {
            return;
        }
        self.commit_composition();
        self.stop_following();
        self.editor.set_selection(Selection::caret(Position { block, offset: 0 }));
        {
            let mut sh = self.shared.borrow_mut();
            sh.scroll = Some(ScrollAnchor { block, offset: px(0.) });
            sh.autoscroll = false;
        }
        window.focus(&self.focus, cx);
        window.invalidate_character_coordinates();
        cx.emit(RichTextEvent::SelectionChanged);
        cx.notify();
    }

    /// Puts the section under `heading` before another heading, or at the end (`None`), and shows it there. The caret
    /// and the keyboard stay where they are.
    pub fn move_section(&mut self, heading: BlockId, before: Option<BlockId>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.commit_composition();
        let moved = !self.locked() && self.editor.move_section(heading, before, Instant::now());
        self.show_moved(moved, heading, window, cx)
    }

    /// Moves the section under `heading` past the one before or after it.
    pub fn shift_section(&mut self, heading: BlockId, down: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.commit_composition();
        let moved = !self.locked() && self.editor.shift_section(heading, down, Instant::now());
        self.show_moved(moved, heading, window, cx)
    }

    fn show_moved(&mut self, moved: bool, heading: BlockId, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if moved {
            self.edited(window, cx);
            let mut sh = self.shared.borrow_mut();
            sh.scroll = Some(ScrollAnchor { block: heading, offset: px(0.) });
            sh.autoscroll = false;
        }
        moved
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Document zoom, clamped to 50%..300%.
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = (zoom * 10.).round().clamp(5., 30.) / 10.;
        self.follow_theme(cx);
        self.shared.borrow_mut().autoscroll = true;
        cx.notify();
    }

    /// Sets the text in another font, size or width. What is on screen stays there.
    pub fn set_look(&mut self, look: PageLook, cx: &mut Context<Self>) {
        let text_size = look.size / layout::BODY_SIZE;
        let same = self.typography.body == look.font && self.text_size == text_size && self.typography.measure == look.measure;
        if same {
            return;
        }
        self.typography.body = look.font;
        self.typography.measure = look.measure;
        self.text_size = text_size;
        self.shared.borrow_mut().cache.clear();
        cx.notify();
    }

    /// How wide the column and the margins at its sides are, before the app's text size.
    pub fn page_width(&self) -> f32 {
        (self.typography.measure + 2. * element::MARGIN) * self.text_size * self.zoom
    }

    /// How much of a page of this width is free at each side of the lines, measured like `page_width`.
    pub fn room_beside(&self, width: f32) -> f32 {
        let lines = (self.typography.measure * self.text_size * self.zoom).min(width - 2. * self.margin(width));
        (width - lines) / 2.
    }

    /// The margin at each side of the text on a page of this width, measured like `page_width`.
    pub(crate) fn margin(&self, width: f32) -> f32 {
        let zoom = self.text_size * self.zoom;
        (element::margin(width / zoom) * zoom).max(self.least_margin)
    }

    /// How far down the text the find or link bar reaches, measured like `page_width`. 0 without one.
    pub fn under_bar(&self) -> f32 {
        // From the top 8, then a row of 24 with 7 above and below it; each more with 6 between them.
        self.bar.as_ref().map_or(0., |bar| if bar.with.is_some() { 80. } else { 50. })
    }

    /// The app's own text size, which everything goes with that is measured like `page_width`.
    pub(crate) fn app_scale(&self) -> f32 {
        self.typography.zoom / (self.text_size * self.zoom)
    }

    /// Asks where the video is that is being watched, when what is typed next begins a paragraph.
    fn note_time(&mut self, cx: &App) {
        // Letters that are put together replace each other until they are accepted. The time is that of the first.
        let marked = self.marked.as_ref().and_then(|(id, r)| self.editor.doc.block(*id)?.text().get(r.clone()));
        let begun = marked.is_some_and(|text| text.contains(char::is_alphabetic));
        let watched = self.watched.clone().filter(|_| !begun && self.editor.begins_paragraph());
        self.editor.watching(watched.and_then(|w| w(cx)));
    }

    /// Takes a time off a paragraph. The page stays where it is.
    pub fn remove_time(&mut self, block: BlockId, time: &VideoTime, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.commit_composition();
        if self.locked() || !self.editor.remove_time(block, time, Instant::now()) {
            return false;
        }
        self.edited(window, cx);
        let mut shared = self.shared.borrow_mut();
        (shared.autoscroll, shared.centre) = (false, false);
        true
    }

    /// Takes the text size and the light or dark look from the app's theme (checked on every render).
    fn follow_theme(&mut self, cx: &App) {
        let Some(theme) = cx.try_global::<gpui_kit::component::Theme>() else {
            self.typography.zoom = self.zoom * self.text_size;
            return;
        };
        self.typography.zoom = self.zoom * self.text_size * f32::from(theme.font_size) / 16.;
        let light = !theme.is_dark();
        if self.studio.is_some_and(|was| was != light) {
            self.studio = Some(light);
            self.palette = Palette::studio(light);
            // Laid-out text carries its colours.
            self.shared.borrow_mut().cache.clear();
        }
    }

    fn moved(&mut self, keep_goal: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !keep_goal {
            self.goal_x = None;
        }
        self.typed_at = None;
        self.follow_caret();
        window.invalidate_character_coordinates();
        cx.emit(RichTextEvent::SelectionChanged);
        cx.notify();
    }

    /// The next frame shows the line with the caret.
    fn follow_caret(&self) {
        let mut sh = self.shared.borrow_mut();
        sh.autoscroll = true;
        sh.centre = self.keep_in_middle;
    }

    fn layout_ix(&self, ix: usize, window: &Window) -> Option<Rc<BlockLayout>> {
        let width = self.shared.borrow().column_width?;
        let b = &self.editor.doc.blocks[ix];
        Some(self.shared.borrow_mut().layout(b, width, &self.typography, &self.palette, window))
    }

    /// Up/Down across blocks of different sizes: keep a goal x in column coordinates, find the
    /// neighbouring visual row (possibly in the previous/next block) and hit-test it at that x.
    pub fn move_vertical(&mut self, down: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let head = self.editor.selection().head;
        let ix = self.editor.ix(head.block);
        let Some(lay) = self.layout_ix(ix, window) else { return };
        let row = lay.row_for(head.offset, self.affinity);
        let x_abs = lay.text_origin.x + lay.x_for(row, head.offset);
        let goal = *self.goal_x.get_or_insert(x_abs);
        let n = self.editor.doc.blocks.len();
        let target = if down {
            if row + 1 < lay.rows.len() {
                Some((ix, row + 1))
            } else if ix + 1 < n {
                Some((ix + 1, 0))
            } else {
                None
            }
        } else if row > 0 {
            Some((ix, row - 1))
        } else if ix > 0 {
            self.layout_ix(ix - 1, window).map(|l| (ix - 1, l.rows.len() - 1))
        } else {
            None
        };
        let (pos, aff) = match target {
            Some((tix, trow)) => {
                let Some(tl) = self.layout_ix(tix, window) else { return };
                let (off, aff) = tl.offset_at(trow, goal - tl.text_origin.x);
                (Position { block: self.editor.doc.blocks[tix].id, offset: off }, aff)
            }
            None => {
                let b = &self.editor.doc.blocks[ix];
                (Position { block: b.id, offset: if down { b.inline.len() } else { 0 } }, Affinity::Downstream)
            }
        };
        let anchor = if extend { self.editor.selection().anchor } else { pos };
        self.editor.set_selection(Selection { anchor, head: pos });
        self.affinity = aff;
        self.moved(true, window, cx);
    }

    fn move_line_edge(&mut self, end: bool, window: &mut Window, cx: &mut Context<Self>) {
        let head = self.editor.selection().head;
        let ix = self.editor.ix(head.block);
        let Some(lay) = self.layout_ix(ix, window) else { return };
        let row = lay.row_for(head.offset, self.affinity);
        let r = lay.row_range(row);
        let off = if end { r.end } else { r.start };
        let last = lay.rows[row].last_in_line;
        // End of a soft-wrapped row: draw the caret at the end of this row, not the next.
        self.affinity = if end && !last { Affinity::Upstream } else { Affinity::Downstream };
        self.editor.set_selection(Selection::caret(Position { block: head.block, offset: off }));
        self.moved(false, window, cx);
    }

    /// The wheel of the mouse was turned over the text, or over the page it is on.
    pub fn wheel(&mut self, e: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll_by(-e.delta.pixel_delta(px(25.5)).y, cx);
        // The IME candidate window follows the caret.
        window.invalidate_character_coordinates();
    }

    /// What a scroll bar moves the text by. Whoever uses it draws this view again after it.
    pub fn scroll_handle(&self) -> TextScroll {
        TextScroll::new(self.shared.clone())
    }

    pub fn scroll_by(&mut self, dy: Pixels, cx: &mut Context<Self>) {
        let first = self.editor.doc.blocks[0].id;
        let mut sh = self.shared.borrow_mut();
        let a = sh.scroll.unwrap_or(ScrollAnchor { block: first, offset: px(0.) });
        sh.scroll = Some(ScrollAnchor { block: a.block, offset: a.offset + dy });
        drop(sh);
        cx.emit(RichTextEvent::Scrolled);
        cx.notify();
    }

    /// Where someone is in the text: the caret, in bytes from the start, and how many paragraphs are scrolled away
    /// above, with the part of the next one that is. `go_to_place` takes both, also in a window of another width.
    pub fn place(&self) -> (usize, f32) {
        let blocks = &self.editor.doc.blocks;
        let head = self.editor.selection().head;
        let before = blocks.iter().take_while(|b| b.id != head.block);
        let caret = before.map(|b| b.inline.len() + 1).sum::<usize>() + head.offset;
        let sh = self.shared.borrow();
        let scrolled = sh.scroll.and_then(|a| {
            let ix = blocks.iter().position(|b| b.id == a.block)?;
            let width = sh.column_width.unwrap_or(px(700.));
            let part = a.offset / sh.height(&blocks[ix], width, &self.typography).max(px(1.));
            Some((ix as f32 + part).max(0.))
        });
        (caret, scrolled.unwrap_or(0.))
    }

    /// Goes to what `place` said, as near to it as the text goes now. The keyboard stays where it is.
    pub fn go_to_place(&mut self, caret: usize, scrolled: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        self.stop_following();
        let blocks = &self.editor.doc.blocks;
        let (mut left, last) = (caret, blocks.len() - 1);
        let mut at = Position { block: blocks[last].id, offset: blocks[last].inline.len() };
        for b in blocks {
            if left <= b.inline.len() {
                let offset = (0..=left).rev().find(|o| b.inline.text.is_char_boundary(*o)).unwrap_or(0);
                at = Position { block: b.id, offset };
                break;
            }
            left -= b.inline.len() + 1;
        }
        if scrolled > 0. {
            let b = &blocks[(scrolled as usize).min(last)];
            let mut sh = self.shared.borrow_mut();
            let width = sh.column_width.unwrap_or(px(700.));
            let offset = sh.height(b, width, &self.typography) * scrolled.fract();
            sh.scroll = Some(ScrollAnchor { block: b.id, offset });
        }
        self.shared.borrow_mut().autoscroll = false;
        self.editor.set_selection(Selection::caret(at));
        window.invalidate_character_coordinates();
        cx.emit(RichTextEvent::SelectionChanged);
        cx.notify();
    }

    fn mouse_down(&mut self, hit: (BlockId, usize, Affinity), shift: bool, clicks: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_composition();
        window.focus(&self.focus, cx);
        let pos = Position { block: hit.0, offset: hit.1 };
        let sel = if shift {
            Selection { anchor: self.editor.selection().anchor, head: pos }
        } else if clicks >= 3 {
            let len = self.editor.doc.block(hit.0).map(|b| b.inline.len()).unwrap_or(0);
            Selection { anchor: Position { block: hit.0, offset: 0 }, head: Position { block: hit.0, offset: len } }
        } else {
            Selection::caret(pos)
        };
        self.editor.set_selection(sel);
        self.affinity = hit.2;
        self.selecting = true;
        self.moved(false, window, cx);
        // The text does not move away under the pointer.
        self.shared.borrow_mut().centre = false;
    }

    fn mouse_drag(&mut self, hit: (BlockId, usize, Affinity), window: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }
        self.commit_composition();
        let anchor = self.editor.selection().anchor;
        self.editor.set_selection(Selection { anchor, head: Position { block: hit.0, offset: hit.1 } });
        self.affinity = hit.2;
        self.moved(false, window, cx);
        self.shared.borrow_mut().centre = false;
    }

    /// The block IME ranges are relative to: the composition's block, else the caret block.
    fn ime_block(&self) -> BlockId {
        match &self.marked {
            Some((b, _)) if self.editor.doc.block(*b).is_some() => *b,
            _ => self.editor.selection().head.block,
        }
    }

    fn ime_text(&self) -> String {
        self.editor.doc.block(self.ime_block()).map(|b| b.inline.text.clone()).unwrap_or_default()
    }

    /// Select a UTF-16 range of the IME block, if the selection is inside one block (a platform
    /// range is meaningless for a cross-block selection, which typing replaces as a whole).
    fn select_utf16(&mut self, range: Range<usize>) {
        let sel = self.editor.selection();
        if sel.anchor.block != sel.head.block {
            return;
        }
        let block = self.ime_block();
        let text = self.ime_text();
        let a = Position { block, offset: from_utf16(&text, range.start) };
        let h = Position { block, offset: from_utf16(&text, range.end) };
        self.editor.set_selection(Selection { anchor: a, head: h });
    }

    /// Select the open composition (bytes in its own block).
    fn select_marked(&mut self) -> bool {
        let Some((block, r)) = self.marked.clone() else { return false };
        if self.editor.doc.block(block).is_none() {
            self.marked = None;
            return false;
        }
        self.editor.set_selection(Selection { anchor: Position { block, offset: r.start }, head: Position { block, offset: r.end } });
        true
    }
}

macro_rules! simple {
    ($cx:expr, $div:expr, $( $action:ty => |$this:ident, $window:ident, $c:ident| $body:expr ),* $(,)?) => {{
        let mut d = $div;
        $( d = d.on_action($cx.listener(move |$this: &mut RichTextView, _: &$action, $window: &mut Window, $c: &mut Context<RichTextView>| {
            // Every command commits an open composition first (design §8.4).
            $this.commit_composition();
            $body
        })); )*
        d
    }};
}

/// The same for keys that change the text, which do nothing where it can only be read.
macro_rules! edits {
    ($cx:expr, $div:expr, $( $action:ty => |$this:ident, $window:ident, $c:ident| $body:expr ),* $(,)?) => {
        simple!($cx, $div, $( $action => |$this, $window, $c| if !$this.locked() { $body } ),*)
    };
}

impl Render for RichTextView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_theme(cx);
        self.shared.borrow_mut().numbers.count(&self.editor.doc, self.editor.version());
        let now = Instant::now;
        let bar = self.render_bar(cx);
        let root = div()
            .id("richtext")
            .key_context(if self.following.is_some() { FOLLOW_CONTEXT } else { CONTEXT })
            .track_focus(&self.focus)
            .role(Role::MultilineTextInput)
            .aria_label(self.name.clone())
            .size_full();
        // The whole text is only put together while a screen reader is connected, and again only once it changed.
        let root = if window.is_a11y_active() { root.aria_value(self.spoken_text()) } else { root };
        let root = simple!(cx, root,
            MoveLeft => |this, window, cx| { this.editor.move_left(false); this.moved(false, window, cx) },
            MoveRight => |this, window, cx| { this.editor.move_right(false); this.moved(false, window, cx) },
            SelectLeft => |this, window, cx| { this.editor.move_left(true); this.moved(false, window, cx) },
            SelectRight => |this, window, cx| { this.editor.move_right(true); this.moved(false, window, cx) },
            MoveWordLeft => |this, window, cx| { this.editor.move_word_left(false); this.moved(false, window, cx) },
            MoveWordRight => |this, window, cx| { this.editor.move_word_right(false); this.moved(false, window, cx) },
            MoveUp => |this, window, cx| this.move_vertical(false, false, window, cx),
            MoveDown => |this, window, cx| this.move_vertical(true, false, window, cx),
            SelectUp => |this, window, cx| this.move_vertical(false, true, window, cx),
            SelectDown => |this, window, cx| this.move_vertical(true, true, window, cx),
            MoveLineStart => |this, window, cx| this.move_line_edge(false, window, cx),
            MoveLineEnd => |this, window, cx| this.move_line_edge(true, window, cx),
            SelectAll => |this, window, cx| { this.editor.select_all(); this.moved(false, window, cx) },
            // Tab has no meaning in a heading, a note or a table, nor where the text can only be read: let it propagate.
            Indent => |this, window, cx| if !this.locked() && this.editor.indent(now()) { this.edited(window, cx) } else { cx.propagate() },
            Outdent => |this, window, cx| if !this.locked() && this.editor.outdent(now()) { this.edited(window, cx) } else { cx.propagate() },
            ZoomIn => |this, window, cx| { this.set_zoom(this.zoom + 0.1, cx); this.moved(true, window, cx) },
            ZoomOut => |this, window, cx| { this.set_zoom(this.zoom - 0.1, cx); this.moved(true, window, cx) },
            ZoomReset => |this, window, cx| { this.set_zoom(1.0, cx); this.moved(true, window, cx) },
            CopySelection => |this, _window, cx| { this.copy(cx); },
            CutSelection => |this, window, cx| this.cut(window, cx),
            PasteClipboard => |this, window, cx| this.paste(false, false, window, cx),
            PastePlainText => |this, window, cx| this.paste(true, false, window, cx),
            PasteAsMarkdown => |this, window, cx| this.paste(true, true, window, cx),
            ToggleQuote => |this, window, cx| { this.command(FormatCommand::Quote, window, cx); },
            EditLink => |this, window, cx| this.open_bar(BarKind::Link, window, cx),
            InsertFootnote => |this, window, cx| { this.insert_footnote(window, cx); },
            TogglePremise => |this, window, cx| { this.toggle_premise(window, cx); },
            MarkGap => |this, window, cx| { this.mark_gap(window, cx); },
            NextGap => |this, window, cx| if !this.next_gap(window, cx) { cx.emit(RichTextEvent::Nothing(Missing::Gap)) },
            FollowWord => |this, window, cx| if !this.follow_word(window, cx) { cx.emit(RichTextEvent::Nothing(Missing::Word)) },
            FollowedNext => |this, window, cx| this.step_followed(true, window, cx),
            FollowedBefore => |this, window, cx| this.step_followed(false, window, cx),
            OpenFollowed => |this, window, cx| this.open_followed(window, cx),
            BackFromFollowed => |this, window, cx| this.back_from_followed(window, cx),
            Find => |this, window, cx| this.open_bar(BarKind::Find, window, cx),
            Replace => |this, window, cx| this.open_replace(window, cx),
            FindNext => |this, window, cx| this.find_step(true, window, cx),
            FindPrevious => |this, window, cx| this.find_step(false, window, cx),
            MoveDocStart => |this, window, cx| {
                let id = this.editor.doc.blocks[0].id;
                this.editor.set_selection(Selection::caret(Position { block: id, offset: 0 }));
                this.moved(false, window, cx)
            },
            MoveDocEnd => |this, window, cx| {
                let p = this.end_of_text();
                this.editor.set_selection(Selection::caret(p));
                this.moved(false, window, cx)
            },
        );
        let root = edits!(cx, root,
            Backspace => |this, window, cx| { this.editor.delete_backward(now()); this.edited(window, cx) },
            Delete => |this, window, cx| { this.editor.delete_forward(now()); this.edited(window, cx) },
            Enter => |this, window, cx| { this.editor.split_block(now()); this.edited(window, cx) },
            LineBreak => |this, window, cx| { this.editor.insert_line_break(now()); this.edited(window, cx) },
            ToggleBold => |this, window, cx| { this.editor.toggle_mark(Marks::BOLD, now()); this.edited(window, cx) },
            ToggleItalic => |this, window, cx| { this.editor.toggle_mark(Marks::ITALIC, now()); this.edited(window, cx) },
            ToggleUnderline => |this, window, cx| { this.editor.toggle_mark(Marks::UNDERLINE, now()); this.edited(window, cx) },
            ToggleStrikethrough => |this, window, cx| { this.editor.toggle_mark(Marks::STRIKE, now()); this.edited(window, cx) },
            StyleNormal => |this, window, cx| { this.command(FormatCommand::Normal, window, cx); },
            StyleTitle => |this, window, cx| { this.editor.set_block_kind(BlockKind::Title, now()); this.edited(window, cx) },
            StyleHeading1 => |this, window, cx| { this.editor.set_block_kind(BlockKind::Heading(1), now()); this.edited(window, cx) },
            StyleHeading2 => |this, window, cx| { this.editor.set_block_kind(BlockKind::Heading(2), now()); this.edited(window, cx) },
            StyleHeading3 => |this, window, cx| { this.editor.set_block_kind(BlockKind::Heading(3), now()); this.edited(window, cx) },
            BulletedList => |this, window, cx| { this.editor.toggle_list(ListChoice::Bulleted, now()); this.edited(window, cx) },
            NumberedList => |this, window, cx| { this.editor.toggle_list(ListChoice::Numbered, now()); this.edited(window, cx) },
            Checklist => |this, window, cx| { this.editor.toggle_list(ListChoice::Checklist, now()); this.edited(window, cx) },
            Undo => |this, window, cx| { this.editor.undo(); this.edited(window, cx) },
            Redo => |this, window, cx| { this.editor.redo(); this.edited(window, cx) },
            ToggleChecked => |this, window, cx| {
                let id = this.editor.selection().head.block;
                if this.editor.toggle_checked_at(id, now()) { this.edited(window, cx) }
            },
        );
        let root = root.on_action(cx.listener(Self::show_menu));
        let view = cx.entity();
        let root = root.child(element::DocElement { view: view.clone() }).context_menu(move |menu, _, cx| Self::menu(&view, menu, cx));
        div().relative().size_full().child(root).children(bar)
    }
}

impl EntityInputHandler for RichTextView {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.ime_text();
        let (s, e) = (from_utf16(&text, range.start), from_utf16(&text, range.end));
        *adjusted = Some(to_utf16(&text, s)..to_utf16(&text, e));
        Some(text[s..e].to_string())
    }

    fn selected_text_range(&mut self, _ignore_disabled: bool, _window: &mut Window, _cx: &mut Context<Self>) -> Option<UTF16Selection> {
        let sel = self.editor.selection();
        let text = self.ime_text();
        let h = to_utf16(&text, sel.head.offset);
        if sel.anchor.block != sel.head.block {
            // Cross-block selections are reported collapsed at the head (IME ranges are leaf-local).
            return Some(UTF16Selection { range: h..h, reversed: false });
        }
        let a = to_utf16(&text, sel.anchor.offset);
        Some(UTF16Selection { range: a.min(h)..a.max(h), reversed: h < a })
    }

    fn marked_text_range(&self, _window: &mut Window, _cx: &mut Context<Self>) -> Option<Range<usize>> {
        let (block, r) = self.marked.as_ref()?;
        let text = &self.editor.doc.block(*block)?.inline.text;
        Some(to_utf16(text, r.start)..to_utf16(text, r.end))
    }

    fn unmark_text(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {
        self.commit_composition();
    }

    fn replace_text_in_range(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        if !self.select_marked()
            && let Some(r) = range
        {
            self.select_utf16(r);
        }
        self.note_time(cx);
        let now = Instant::now();
        match self.editor.is_composing() {
            true => self.editor.insert_text_with(text, EditIntent::Composition, now),
            false if self.smart_punctuation => self.editor.type_text(text, now),
            false => self.editor.type_plainly(text, now),
        }
        self.commit_composition();
        self.edited(window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.locked() {
            return;
        }
        if self.marked.is_none() {
            // A composition starts: it needs a text block, and is one undo step from here on.
            self.editor.ensure_text_caret(Instant::now());
            self.editor.begin_composition();
        }
        if !self.select_marked()
            && let Some(r) = range
        {
            self.select_utf16(r);
        }
        self.note_time(cx);
        self.editor.insert_text_with(new_text, EditIntent::Composition, Instant::now());
        let head = self.editor.selection().head;
        let last_line = new_text.rsplit('\n').next().unwrap_or("");
        if new_text.is_empty() {
            // Composition cancelled (all preedit deleted).
            self.commit_composition();
        } else {
            let start = head.offset - last_line.len();
            self.marked = Some((head.block, start..head.offset));
            if let Some(ns) = new_selected_range {
                let text = self.ime_text();
                let s16 = to_utf16(&text, start);
                let a = Position { block: head.block, offset: from_utf16(&text, s16 + ns.start) };
                let h = Position { block: head.block, offset: from_utf16(&text, s16 + ns.end) };
                self.editor.set_selection(Selection { anchor: a, head: h });
            }
        }
        self.edited(window, cx);
    }

    fn bounds_for_range(&mut self, range_utf16: Range<usize>, _element_bounds: Bounds<Pixels>, _window: &mut Window, _cx: &mut Context<Self>) -> Option<Bounds<Pixels>> {
        let block = self.ime_block();
        let text = self.ime_text();
        let off = from_utf16(&text, range_utf16.start);
        let sh = self.shared.borrow();
        let placed = sh.placed(block)?;
        let l = &placed.layout;
        let p = l.position(off, self.affinity);
        let origin = point(placed.origin.x + l.text_origin.x + p.x, placed.origin.y + l.text_origin.y + p.y);
        Some(Bounds::new(origin, size(px(2.), l.m.line_height)))
    }

    fn character_index_for_point(&mut self, point: Point<Pixels>, _window: &mut Window, _cx: &mut Context<Self>) -> Option<usize> {
        let (id, off, _) = self.shared.borrow().hit_test(point)?;
        if id != self.ime_block() {
            return None;
        }
        Some(to_utf16(&self.ime_text(), off))
    }

    fn accepts_text_input(&self, _window: &mut Window, _cx: &mut Context<Self>) -> bool {
        !self.locked()
    }
}
