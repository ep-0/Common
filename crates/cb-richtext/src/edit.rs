//! Editing: positions, invertible steps, transactions with undo grouping, and commands.
//!
//! Every change is a `Transaction` of `Step`s. A step is invertible on its own (it stores what it
//! removed), so undo applies the inverted steps in reverse order and redo re-applies them. A
//! programmatic insert (quote from the Book) is one transaction, so it is one undo step.
//!
//! Every applied step is also recorded in a bounded position journal, so a position captured
//! earlier (the Margin's stored caret) is mapped through later edits instead of trusted (§4).
//! After any structural step, `Document::normalize` repairs container paths and its repairs are
//! applied as ordinary steps of the same transaction (§3.2), so undo stays exact.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::time::{Duration, Instant};

use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation as _};

use std::sync::Arc;

use indent::{next_stop, prev_stop};

use super::inline::{Inline, Link, LinkKind, Marks, Style};
use super::{Block, BlockId, BlockKind, Container, ContainerId, Document, HeadingMap, ListItem, ListKind, VideoTime, markdown};

mod bibliography;
mod find;
mod follow;
mod gaps;
mod indent;
mod meant;
mod notes;
mod premises;
mod whole;
mod sections;
mod times;
mod typing;

pub use bibliography::{BIBLIOGRAPHY, Work};
pub use find::FindOptions;
pub use follow::Followed;
pub use indent::INDENT;
pub use notes::Fragment;
pub use sections::Section;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Position {
    pub block: BlockId,
    /// Byte offset into the block text, on a grapheme boundary (always 0 in Rule and Raw blocks).
    pub offset: usize,
}

/// A position plus the journal version it was taken at; `Editor::resolve_anchor` maps it through
/// every later step. This is what the app stores for "insert at the caret I left".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    pub pos: Position,
    pub version: u64,
}

/// Which side of a soft wrap the caret is drawn on (view concern; kept here so selection
/// snapshots carry it).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Affinity {
    Upstream,
    #[default]
    Downstream,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Position,
    pub head: Position,
}

impl Selection {
    pub fn caret(p: Position) -> Selection {
        Selection { anchor: p, head: p }
    }
    pub fn is_collapsed(&self) -> bool {
        self.anchor == self.head
    }
}

/// Offsets `lo..=hi` of removed block `from` now live in block `to` starting at `at`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seg {
    pub from: BlockId,
    pub lo: usize,
    pub hi: usize,
    pub to: BlockId,
    pub at: usize,
}

impl Seg {
    fn identity(id: BlockId) -> Seg {
        Seg { from: id, lo: 0, hi: usize::MAX, to: id, at: 0 }
    }
    fn inverted(&self) -> Seg {
        Seg { from: self.to, lo: self.at, hi: self.at.saturating_add(self.hi - self.lo), to: self.from, at: self.lo }
    }
}

#[derive(Clone, Debug)]
pub enum Step {
    /// Replace `at..at+removed.len()` of one block's inline content with `inserted`.
    Text { block: BlockId, at: usize, removed: Inline, inserted: Inline, dirty: (bool, bool) },
    /// Replace `removed.len()` whole blocks starting at `index` with `inserted` (snapshots), with
    /// the position map from removed to inserted blocks.
    Blocks { index: usize, removed: Vec<Block>, inserted: Vec<Block>, map: Vec<Seg> },
    /// The times of one block (`times.rs`).
    Times { block: BlockId, removed: Vec<VideoTime>, inserted: Vec<VideoTime>, dirty: (bool, bool) },
    /// Another text altogether (`Editor::replace_text`), so that undo gives back the one before it, byte for byte.
    Whole { removed: Arc<Document>, inserted: Arc<Document>, map: Vec<Seg> },
}

impl Step {
    pub fn apply(&self, doc: &mut Document) {
        match self {
            Step::Text { block, at, removed, inserted, dirty } => {
                let rev = doc.fresh_rev();
                let ix = doc.index_of(*block).expect("text step on a missing block");
                let b = &mut doc.blocks[ix];
                b.inline.replace(*at..*at + removed.len(), inserted);
                b.dirty = dirty.1;
                b.rev = rev;
            }
            Step::Blocks { index, removed, inserted, .. } => {
                doc.blocks.splice(*index..*index + removed.len(), inserted.iter().cloned());
            }
            Step::Times { block, inserted, dirty, .. } => {
                let rev = doc.fresh_rev();
                let ix = doc.index_of(*block).expect("times step on a missing block");
                let b = &mut doc.blocks[ix];
                b.times.clone_from(inserted);
                b.dirty = dirty.1;
                b.rev = rev;
            }
            Step::Whole { inserted, .. } => whole::put(doc, inserted),
        }
    }

    pub fn inverted(&self) -> Step {
        match self {
            Step::Text { block, at, removed, inserted, dirty } => Step::Text {
                block: *block,
                at: *at,
                removed: inserted.clone(),
                inserted: removed.clone(),
                dirty: (dirty.1, dirty.0),
            },
            Step::Blocks { index, removed, inserted, map } => Step::Blocks {
                index: *index,
                removed: inserted.clone(),
                inserted: removed.clone(),
                map: map.iter().map(Seg::inverted).collect(),
            },
            Step::Times { block, removed, inserted, dirty } => Step::Times {
                block: *block,
                removed: inserted.clone(),
                inserted: removed.clone(),
                dirty: (dirty.1, dirty.0),
            },
            Step::Whole { removed, inserted, map } => Step::Whole {
                removed: inserted.clone(),
                inserted: removed.clone(),
                map: map.iter().map(Seg::inverted).collect(),
            },
        }
    }
}

/// What the position journal keeps of a step (no block snapshots).
#[derive(Clone, Debug)]
enum MapEntry {
    Text { block: BlockId, at: usize, removed: usize, inserted: usize },
    Blocks { removed: Vec<BlockId>, map: Vec<Seg>, first_inserted: Option<BlockId>, next: Option<BlockId>, prev: Option<BlockId> },
}

impl MapEntry {
    fn removes(&self, id: BlockId) -> bool {
        matches!(self, MapEntry::Blocks { removed, .. } if removed.contains(&id))
    }

    fn map(&self, p: Position) -> Position {
        match self {
            MapEntry::Text { block, at, removed, inserted } => {
                if p.block != *block || p.offset <= *at {
                    p
                } else if p.offset >= at + removed {
                    Position { block: p.block, offset: (p.offset - removed).saturating_add(*inserted) }
                } else {
                    Position { block: p.block, offset: at + inserted }
                }
            }
            MapEntry::Blocks { removed, map, first_inserted, next, prev } => {
                if !removed.contains(&p.block) {
                    return p;
                }
                let segs: Vec<&Seg> = map.iter().filter(|s| s.from == p.block).collect();
                if let Some(s) = segs.iter().find(|s| s.lo <= p.offset && p.offset <= s.hi) {
                    return Position { block: s.to, offset: s.at.saturating_add(p.offset - s.lo) };
                }
                if let Some(s) = segs.iter().filter(|s| s.lo <= p.offset).max_by_key(|s| s.lo) {
                    return Position { block: s.to, offset: s.at.saturating_add(s.hi - s.lo) };
                }
                if let Some(s) = segs.first() {
                    return Position { block: s.to, offset: s.at };
                }
                match (first_inserted, next, prev) {
                    (Some(b), _, _) | (None, Some(b), _) => Position { block: *b, offset: 0 },
                    (None, None, Some(b)) => Position { block: *b, offset: usize::MAX },
                    _ => p,
                }
            }
        }
    }
}

const JOURNAL_MAX: usize = 8192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditIntent {
    Typing,
    Backspace,
    DeleteForward,
    /// IME composition updates; all of one composition become one undo step.
    Composition,
    /// Never coalesces (formatting, Enter, paste, programmatic inserts).
    Other,
}

impl EditIntent {
    fn coalesces(self) -> bool {
        !matches!(self, EditIntent::Other)
    }
}

#[derive(Clone, Debug)]
pub struct Transaction {
    pub steps: Vec<Step>,
    pub before: Selection,
    pub after: Selection,
    pub intent: EditIntent,
    pub time: Instant,
    /// The IME composition this transaction belongs to (squashed when it ends).
    pub group: Option<u64>,
}

#[derive(Debug)]
pub struct History {
    undo: Vec<Transaction>,
    redo: Vec<Transaction>,
    pub group_interval: Duration,
    pub limit: usize,
    barrier: bool,
}

impl Default for History {
    fn default() -> Self {
        History { undo: Vec::new(), redo: Vec::new(), group_interval: Duration::from_millis(600), limit: 1000, barrier: false }
    }
}

impl History {
    /// The next transaction starts a new undo group (caret jump, focus change, mark toggle).
    pub fn barrier(&mut self) {
        self.barrier = true;
    }

    fn push(&mut self, tx: Transaction) {
        if !self.barrier
            && tx.intent.coalesces()
            && let Some(last) = self.undo.last_mut()
            && last.intent == tx.intent
            && last.group == tx.group
            && last.after == tx.before
            && tx.time.saturating_duration_since(last.time) <= self.group_interval
        {
            last.steps.extend(tx.steps);
            last.after = tx.after;
            last.time = tx.time;
        } else {
            self.undo.push(tx);
            if self.undo.len() > self.limit {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.barrier = false;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn len(&self) -> usize {
        self.undo.len()
    }
    pub fn is_empty(&self) -> bool {
        self.undo.is_empty()
    }
}

/// Toolbar state at the caret / over the selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveState {
    pub marks: Marks,
    pub block: BlockKind,
    pub list: Option<ListKind>,
    pub task: bool,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Whether the Title entry of the style menu is enabled (title slot of a TitleFirst essay).
    pub title_allowed: bool,
    /// Whether heading entries are enabled (not on task items, not in Rule/Raw/Code blocks).
    pub headings_allowed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListChoice {
    Bulleted,
    Numbered,
    Checklist,
}

/// Model-level editor: document + selection + history. No gpui.
pub struct Editor {
    pub doc: Document,
    sel: Selection,
    pub history: History,
    /// Typing style after a mark toggle with a collapsed selection (Word's "pending format").
    pending: Option<Style>,
    journal: VecDeque<MapEntry>,
    journal_base: u64,
    /// How often another text took the place of the whole one (`whole.rs`).
    replaced: u64,
    composing: Option<u64>,
    next_group: u64,
    /// The mark changed last while typing, and the last opening single one (`typing.rs`).
    changed: Option<typing::Changed>,
    opened: Option<Anchor>,
    /// Where the video is that is watched while the next letters are typed (`times.rs`).
    watching: Option<VideoTime>,
    /// Run `Document::debug_check` after every transaction (debug builds by default).
    pub check_invariants: bool,
}


fn prev_word(s: &str, off: usize) -> usize {
    for (i, seg) in s[..off].split_word_bound_indices().rev() {
        if !seg.trim().is_empty() {
            return i;
        }
    }
    0
}

fn next_word(s: &str, off: usize) -> usize {
    let mut seen_word = false;
    for (i, seg) in s[off..].split_word_bound_indices() {
        let blank = seg.trim().is_empty();
        if seen_word && !blank {
            return off + i;
        }
        if !blank {
            seen_word = true;
        }
    }
    s.len()
}

/// Depth of the innermost list item of `path`, if the innermost container is an item.
fn item_depth(path: &[Container]) -> Option<(usize, &ListItem)> {
    match path.last() {
        Some(Container::Item(it)) => Some((path.len() - 1, it)),
        _ => None,
    }
}

impl Editor {
    pub fn new(doc: Document) -> Editor {
        let first = doc.blocks[0].id;
        let mut ed = Editor {
            doc,
            sel: Selection::caret(Position { block: first, offset: 0 }),
            history: History::default(),
            pending: None,
            journal: VecDeque::new(),
            journal_base: 0,
            replaced: 0,
            composing: None,
            next_group: 1,
            changed: None,
            opened: None,
            watching: None,
            check_invariants: cfg!(debug_assertions),
        };
        ed.sel = Selection::caret(ed.snap(ed.sel.head));
        ed
    }

    pub fn from_markdown(src: &str) -> Editor {
        Editor::new(markdown::parse(src))
    }

    pub fn to_markdown(&self) -> String {
        markdown::serialize(&self.doc)
    }

    pub fn selection(&self) -> Selection {
        self.sel
    }

    /// Navigation and mouse selection. Breaks the undo group and clears the pending style.
    /// Positions are resolved (clamped, snapped to a grapheme; offset 0 in Rule/Raw blocks).
    pub fn set_selection(&mut self, sel: Selection) {
        let sel = Selection { anchor: self.resolve(sel.anchor), head: self.resolve(sel.head) };
        if sel != self.sel {
            self.history.barrier();
            self.pending = None;
            self.changed = None;
        }
        self.sel = sel;
    }

    pub fn ix(&self, id: BlockId) -> usize {
        self.doc.index_of(id).expect("position refers to a live block")
    }

    // ---------------------------------------------------------------- positions

    /// Journal version: the number of steps applied so far.
    pub fn version(&self) -> u64 {
        self.journal_base + self.journal.len() as u64
    }

    pub fn anchor_at(&self, p: Position) -> Anchor {
        Anchor { pos: p, version: self.version() }
    }

    /// Maps an anchor through every step applied since it was taken. Anchors older than the
    /// journal fall back to `resolve`.
    pub fn resolve_anchor(&self, a: Anchor) -> Position {
        if a.version < self.journal_base {
            return self.resolve(a.pos);
        }
        let mut p = a.pos;
        for e in self.journal.iter().skip((a.version - self.journal_base) as usize) {
            p = e.map(p);
        }
        self.snap(p)
    }

    /// Makes any position usable: a live block is clamped and snapped; a removed block is followed
    /// through the journal from the step that removed it; otherwise the caret is used.
    pub fn resolve(&self, p: Position) -> Position {
        if self.doc.block(p.block).is_some() {
            return self.snap(p);
        }
        if let Some(k) = self.journal.iter().rposition(|e| e.removes(p.block)) {
            let mut q = p;
            for e in self.journal.iter().skip(k) {
                q = e.map(q);
            }
            return self.snap(q);
        }
        self.snap(self.sel.head)
    }

    fn snap(&self, p: Position) -> Position {
        let Some(b) = self.doc.block(p.block) else {
            let h = self.sel.head;
            return if self.doc.block(h.block).is_some() && h != p {
                self.snap(h)
            } else {
                Position { block: self.doc.blocks[0].id, offset: 0 }
            };
        };
        if b.kind.is_atomic() {
            return Position { block: p.block, offset: 0 };
        }
        let t = &b.inline.text;
        let mut off = p.offset.min(t.len());
        while !t.is_char_boundary(off) {
            off -= 1;
        }
        let mut gc = GraphemeCursor::new(off, t.len(), true);
        if !gc.is_boundary(t, 0).unwrap_or(true) {
            off = gc.prev_boundary(t, 0).ok().flatten().unwrap_or(0);
        }
        Position { block: p.block, offset: off }
    }

    fn key(&self, p: Position) -> (usize, usize) {
        (self.ix(p.block), p.offset)
    }

    /// (start, end) of the selection in document order.
    pub fn ordered(&self) -> (Position, Position) {
        let (a, h) = (self.sel.anchor, self.sel.head);
        if self.key(a) <= self.key(h) { (a, h) } else { (h, a) }
    }

    /// Per-block byte ranges covered by the selection.
    pub fn selected_ranges(&self) -> Vec<(BlockId, Range<usize>)> {
        let (s, e) = self.ordered();
        let (si, ei) = (self.ix(s.block), self.ix(e.block));
        (si..=ei)
            .map(|ix| {
                let b = &self.doc.blocks[ix];
                let start = if ix == si { s.offset } else { 0 };
                let end = if ix == ei { e.offset } else { b.inline.len() };
                (b.id, start..end)
            })
            .collect()
    }

    pub fn selected_text(&self) -> String {
        let mut out = String::new();
        for (k, (id, r)) in self.selected_ranges().into_iter().enumerate() {
            if k > 0 {
                out.push('\n');
            }
            if let Some(b) = self.doc.block(id) {
                out.push_str(&b.inline.text[r]);
            }
        }
        out
    }

    /// The paragraph containing the caret: (id, text) for "related to this paragraph" queries.
    pub fn caret_paragraph(&self) -> (BlockId, String) {
        let id = self.sel.head.block;
        let text = self.doc.block(id).map(|b| self.doc.with_numbers(&b.inline).replace(crate::inline::ATOM_CHAR, ""));
        (id, text.unwrap_or_default())
    }

    // ---------------------------------------------------------------- transaction plumbing

    fn run(&mut self, intent: EditIntent, now: Instant, f: impl FnOnce(&mut Self, &mut Vec<Step>)) {
        let before = self.sel;
        let mut steps = Vec::new();
        let begun = self.begun_at(intent);
        f(self, &mut steps);
        let tended = self.tend_notes(&mut steps);
        self.tend_premises(&mut steps);
        if steps.iter().any(|s| matches!(s, Step::Blocks { .. })) {
            self.normalize_after(&mut steps);
        }
        self.tend_times(&mut steps, begun);
        self.sel = Selection { anchor: self.snap(self.sel.anchor), head: self.snap(self.sel.head) };
        if !steps.is_empty() {
            // What takes a note with it is an undo step of its own.
            let intent = if tended && intent != EditIntent::Composition { EditIntent::Other } else { intent };
            let group = if intent == EditIntent::Composition { self.composing } else { None };
            self.history.push(Transaction { steps, before, after: self.sel, intent, time: now, group });
            if tended {
                self.history.barrier();
            }
        }
        if self.check_invariants {
            self.doc.debug_check();
        }
    }

    fn normalize_after(&mut self, steps: &mut Vec<Step>) {
        let (mut lo, mut hi) = (usize::MAX, 0);
        for s in steps.iter() {
            if let Step::Blocks { index, inserted, .. } = s {
                lo = lo.min(*index);
                hi = hi.max(index + inserted.len() + 1);
            }
        }
        // Later steps can shift earlier indices; widen by the net growth.
        hi = hi.max(lo + 1) + steps.len();
        let repairs = self.doc.normalize(lo.saturating_sub(1)..hi);
        for (i, b) in repairs {
            self.replace_blocks(steps, i, 1, vec![b], vec![]);
        }
    }

    fn apply_step(&mut self, step: &Step) {
        let entry = match step {
            Step::Text { block, at, removed, inserted, .. } => {
                MapEntry::Text { block: *block, at: *at, removed: removed.len(), inserted: inserted.len() }
            }
            Step::Blocks { index, removed, inserted, map } => MapEntry::Blocks {
                removed: removed.iter().map(|b| b.id).collect(),
                map: map.clone(),
                first_inserted: inserted.first().map(|b| b.id),
                next: self.doc.blocks.get(index + removed.len()).map(|b| b.id),
                prev: index.checked_sub(1).and_then(|i| self.doc.blocks.get(i)).map(|b| b.id),
            },
            // Every place in the text is where it was.
            Step::Times { block, .. } => MapEntry::Text { block: *block, at: 0, removed: 0, inserted: 0 },
            Step::Whole { removed, inserted, map } => MapEntry::Blocks {
                removed: removed.blocks.iter().map(|b| b.id).collect(),
                map: map.clone(),
                first_inserted: inserted.blocks.first().map(|b| b.id),
                next: None,
                prev: None,
            },
        };
        step.apply(&mut self.doc);
        self.replaced += u64::from(matches!(step, Step::Whole { .. }));
        self.journal.push_back(entry);
        if self.journal.len() > JOURNAL_MAX {
            self.journal.pop_front();
            self.journal_base += 1;
        }
    }

    fn apply(&mut self, steps: &mut Vec<Step>, step: Step) {
        self.apply_step(&step);
        steps.push(step);
    }

    fn text_step(&mut self, steps: &mut Vec<Step>, block: BlockId, range: Range<usize>, inserted: Inline) {
        let b = &self.doc.blocks[self.ix(block)];
        let removed = b.inline.slice(range.clone());
        let step = Step::Text { block, at: range.start, removed, inserted, dirty: (b.dirty, true) };
        self.apply(steps, step);
    }

    /// Replaces `count` blocks at `index`. Blocks that keep their id map positions to themselves;
    /// `segs` gives the rest (merges, splits).
    fn replace_blocks(&mut self, steps: &mut Vec<Step>, index: usize, count: usize, inserted: Vec<Block>, mut segs: Vec<Seg>) {
        let removed = self.doc.blocks[index..index + count].to_vec();
        for r in &removed {
            if inserted.iter().any(|b| b.id == r.id) && !segs.iter().any(|s| s.from == r.id) {
                segs.push(Seg::identity(r.id));
            }
        }
        self.apply(steps, Step::Blocks { index, removed, inserted, map: segs });
    }

    /// A copy of `b` marked dirty with a fresh revision.
    fn touched(&mut self, b: &Block) -> Block {
        let mut nb = b.clone();
        nb.dirty = true;
        nb.rev = self.doc.fresh_rev();
        nb
    }

    /// Replaces the block at `ix` with `f(copy)`.
    fn update_block(&mut self, steps: &mut Vec<Step>, ix: usize, f: impl FnOnce(&mut Block)) {
        let b = self.doc.blocks[ix].clone();
        let mut nb = self.touched(&b);
        f(&mut nb);
        self.replace_blocks(steps, ix, 1, vec![nb], vec![]);
    }

    /// For every block from `from` on that is inside item `x` at depth `d`: replace that container
    /// with `with` (a continuation copy of another item) or remove it (`None`). Used when the
    /// leaf that opened `x` is merged away, turned into a non-item, or split.
    fn reparent(&mut self, steps: &mut Vec<Step>, from: usize, x: ContainerId, d: usize, with: Option<Container>) {
        let mut j = from;
        while j < self.doc.blocks.len() {
            let p = &self.doc.blocks[j].path;
            if p.get(d).map(Container::id) != Some(x) {
                break;
            }
            let with = with.clone();
            self.update_block(steps, j, |b| match with {
                Some(c) => b.path[d] = c,
                None => {
                    b.path.remove(d);
                }
            });
            j += 1;
        }
    }

    fn fresh_item(&mut self, kind: ListKind, checked: Option<bool>) -> ListItem {
        ListItem { id: self.doc.fresh_cid(), ..ListItem::new(kind, checked) }
    }

    fn delete_selection(&mut self, steps: &mut Vec<Step>) {
        let (s, e) = self.ordered();
        if s == e {
            return;
        }
        let (si, ei) = (self.ix(s.block), self.ix(e.block));
        if si == ei {
            self.text_step(steps, s.block, s.offset..e.offset, Inline::default());
            // Times go with the words, also when others come at once. But letters that are being put together are replaced
            // again and again, and have the time of the first.
            let same_words = self.composing.is_some() && self.history.undo.last().is_some_and(|t| t.group == self.composing);
            if !same_words && !self.doc.blocks[si].has_words() {
                self.times_step(steps, s.block, Vec::new());
            }
            self.sel = Selection::caret(s);
            return;
        }
        let first = self.doc.blocks[si].clone();
        let last = self.doc.blocks[ei].clone();
        // Of each its times, if words of it are left.
        let left = |b: &Block, r: Range<usize>| {
            if crate::times::has_words(&b.inline.text[r]) { b.times.clone() } else { Vec::new() }
        };
        // An atomic block where the selection starts is covered; one where it ends is not (its
        // only offset, 0, is before it).
        let keep_first = !first.kind.is_atomic();
        if last.kind.is_atomic() {
            let mut keep = Vec::new();
            let mut segs = Vec::new();
            if keep_first {
                let mut head = self.touched(&first);
                head.inline = first.inline.slice(0..s.offset);
                head.times = left(&first, 0..s.offset);
                segs.push(Seg { from: first.id, lo: 0, hi: s.offset, to: first.id, at: 0 });
                keep.push(head);
            }
            self.replace_blocks(steps, si, ei - si, keep, segs);
            self.sel = Selection::caret(if keep_first { s } else { Position { block: last.id, offset: 0 } });
            return;
        }
        let tail = last.inline.slice(e.offset..last.inline.len());
        if keep_first && (first.kind.is_note() || last.kind.is_note()) {
            // A note never joins the text, nor another note.
            let (mut head, mut rest) = (self.touched(&first), self.touched(&last));
            head.inline = first.inline.slice(0..s.offset);
            head.times = left(&first, 0..s.offset);
            rest.inline = tail;
            let segs = vec![
                Seg { from: first.id, lo: 0, hi: s.offset, to: first.id, at: 0 },
                Seg { from: last.id, lo: e.offset, hi: last.inline.len(), to: last.id, at: 0 },
            ];
            self.replace_blocks(steps, si, ei - si + 1, vec![head, rest], segs);
            self.sel = Selection::caret(s);
            return;
        }
        let (mut merged, segs, caret) = if keep_first {
            let mut m = self.touched(&first);
            let mut inl = first.inline.slice(0..s.offset);
            if first.kind.is_code() {
                // Text joining a code block becomes its Markdown source, so marks and link
                // destinations are kept as text rather than silently dropped (§4).
                let formatted = tail.runs.iter().any(|r| r.style.marks != Marks::NONE || r.style.link.is_some());
                let src = if formatted && !tail.text.trim().is_empty() {
                    let lead = &tail.text[..tail.text.len() - tail.text.trim_start().len()];
                    let trail = &tail.text[tail.text.trim_end().len()..];
                    format!("{lead}{}{trail}", markdown::inline_markdown(&tail, "", "").replace("\\\n", "\n"))
                } else {
                    tail.source_text()
                };
                inl.append(&Inline::plain(&src));
            } else if first.kind.is_textual() && last.kind.is_code() {
                inl.append(&Inline::plain(&tail.text));
            } else {
                inl.append(&tail);
            }
            m.inline = inl;
            let segs = vec![
                Seg { from: first.id, lo: 0, hi: s.offset, to: first.id, at: 0 },
                Seg { from: last.id, lo: e.offset, hi: last.inline.len(), to: first.id, at: s.offset },
            ];
            (m, segs, s)
        } else {
            let mut m = self.touched(&last);
            m.inline = tail;
            let segs = vec![Seg { from: last.id, lo: e.offset, hi: last.inline.len(), to: last.id, at: 0 }];
            (m, segs, Position { block: last.id, offset: 0 })
        };
        if s.offset == 0 && first.kind.is_premise() && last.kind.is_premise() {
            // All of the first one is gone.
            merged.kind = last.kind.clone();
        }
        if matches!(merged.kind, BlockKind::Title | BlockKind::Heading(_)) {
            merged.inline.text = merged.inline.text.replace('\n', " ");
        }
        let first_left = if keep_first { left(&first, 0..s.offset) } else { Vec::new() };
        merged.times = crate::times::joined(&first_left, &left(&last, e.offset..last.inline.len()));
        self.replace_blocks(steps, si, ei - si + 1, vec![merged], segs);
        self.sel = Selection::caret(caret);
    }

    // ---------------------------------------------------------------- typing

    pub fn insert_text(&mut self, text: &str, now: Instant) {
        self.insert_text_with(text, EditIntent::Typing, now);
    }

    pub fn insert_text_with(&mut self, text: &str, intent: EditIntent, now: Instant) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.run(intent, now, |ed, steps| {
            ed.delete_selection(steps);
            for (k, line) in text.split('\n').enumerate() {
                if k > 0 {
                    ed.split_here(steps, false);
                }
                if !line.is_empty() {
                    ed.insert_plain(steps, line);
                }
            }
        });
    }

    /// Before an IME composition starts: a caret on a Rule or Raw block moves into a new empty
    /// paragraph after it (the composition needs a text block to live in).
    pub fn ensure_text_caret(&mut self, now: Instant) {
        let b = &self.doc.blocks[self.ix(self.sel.head.block)];
        if !b.kind.is_atomic() || !self.sel.is_collapsed() {
            return;
        }
        self.run(EditIntent::Other, now, |ed, steps| ed.paragraph_after_atomic(steps, Inline::default()));
    }

    fn paragraph_after_atomic(&mut self, steps: &mut Vec<Step>, inline: Inline) {
        let ix = self.ix(self.sel.head.block);
        let path = super::continuation_path(&self.doc.blocks[ix].path);
        let len = inline.len();
        let nb = self.doc.new_block(BlockKind::Paragraph, path, inline);
        let id = nb.id;
        self.replace_blocks(steps, ix + 1, 0, vec![nb], vec![]);
        self.sel = Selection::caret(Position { block: id, offset: len });
    }

    fn insert_plain(&mut self, steps: &mut Vec<Step>, s: &str) {
        let p = self.sel.head;
        let ix = self.ix(p.block);
        let b = &self.doc.blocks[ix];
        if b.kind.is_atomic() {
            return self.paragraph_after_atomic(steps, Inline::plain(s));
        }
        let style = if b.kind.is_textual() {
            self.pending.take().unwrap_or_else(|| b.inline.typing_style(p.offset))
        } else {
            Style::plain()
        };
        self.text_step(steps, p.block, p.offset..p.offset, Inline::styled(s, style));
        self.sel = Selection::caret(Position { block: p.block, offset: p.offset + s.len() });
    }

    /// Shift+Enter: a hard line break inside a paragraph.
    pub fn insert_line_break(&mut self, now: Instant) {
        let kind = self.doc.blocks[self.ix(self.sel.head.block)].kind.clone();
        if kind != BlockKind::Paragraph && !kind.is_note() {
            return self.split_block(now);
        }
        self.run(EditIntent::Other, now, |ed, steps| {
            ed.delete_selection(steps);
            let p = ed.sel.head;
            let b = &ed.doc.blocks[ed.ix(p.block)];
            if b.kind != BlockKind::Paragraph && !b.kind.is_note() {
                return ed.split_here(steps, false);
            }
            let style = b.inline.typing_style(p.offset);
            ed.text_step(steps, p.block, p.offset..p.offset, Inline::styled("\n", style));
            ed.sel = Selection::caret(Position { block: p.block, offset: p.offset + 1 });
        });
    }

    /// Enter.
    pub fn split_block(&mut self, now: Instant) {
        self.run(EditIntent::Other, now, |ed, steps| {
            ed.delete_selection(steps);
            match ed.note_at_caret() {
                Some(note) => ed.leave_note(steps, &note),
                None => ed.split_here(steps, false),
            }
        });
    }

    fn split_here(&mut self, steps: &mut Vec<Step>, trim: bool) {
        let p = self.sel.head;
        let ix = self.ix(p.block);
        let b = self.doc.blocks[ix].clone();
        match b.kind {
            BlockKind::Code { .. } => {
                self.text_step(steps, p.block, p.offset..p.offset, Inline::plain("\n"));
                self.sel = Selection::caret(Position { block: p.block, offset: p.offset + 1 });
                return;
            }
            BlockKind::Note(_) => {
                let style = b.inline.typing_style(p.offset);
                self.text_step(steps, p.block, p.offset..p.offset, Inline::styled("\n", style));
                self.sel = Selection::caret(Position { block: p.block, offset: p.offset + 1 });
                return;
            }
            BlockKind::Raw | BlockKind::Rule => return self.paragraph_after_atomic(steps, Inline::default()),
            _ => {}
        }
        // Enter in an empty list item: one level out (Word); at the top level it leaves the list.
        if b.inline.is_empty() && b.list_item().is_some_and(|i| i.first) {
            self.outdent_at(steps, ix);
            return;
        }
        let len = b.inline.len();
        if b.kind.is_premise() && p.offset == 0 {
            if len == 0 {
                return self.update_block(steps, ix, |nb| nb.kind = BlockKind::Paragraph);
            }
            // What is there keeps its label, and with it what refers to it.
            let nb = self.doc.new_block(self.new_premise(), Vec::new(), Inline::default());
            return self.replace_blocks(steps, ix, 0, vec![nb], vec![]);
        }
        // The Title stays first (I5): Enter at its start opens a Normal paragraph after it.
        if b.kind == BlockKind::Title && p.offset == 0 && len > 0 {
            let nb = self.doc.new_block(BlockKind::Paragraph, Vec::new(), Inline::default());
            let id = nb.id;
            self.replace_blocks(steps, ix + 1, 0, vec![nb], vec![]);
            self.sel = Selection::caret(Position { block: id, offset: 0 });
            return;
        }
        // Programmatic inserts trim spaces/tabs at the cut (Markdown can only keep a paragraph's
        // edge spaces as entities such as &#32;). Enter keeps them, like Word, so that
        // Enter then Backspace restores the text exactly.
        let t = &b.inline.text;
        let (cut_a, cut_b) = if trim {
            (t[..p.offset].trim_end_matches([' ', '\t']).len(), len - t[p.offset..].trim_start_matches([' ', '\t']).len())
        } else {
            (p.offset, p.offset)
        };
        let mut head = self.touched(&b);
        head.inline = b.inline.slice(0..cut_a);
        // "Style for following paragraph": Title is followed by Normal; a heading split at its end too.
        let tail_kind = if b.kind.is_premise() {
            self.new_premise()
        } else if b.kind == BlockKind::Title || (!matches!(b.kind, BlockKind::Paragraph) && p.offset == len) {
            BlockKind::Paragraph
        } else {
            b.kind.clone()
        };
        let mut tail_path = super::continuation_path(&b.path);
        let mut new_item = None;
        if !trim
            && let Some((d, item)) = item_depth(&b.path)
            && item.first
        {
            // Enter in an item's first leaf starts a new sibling item that takes the rest of it.
            let checked = item.checked.map(|_| false);
            let mut ni = self.fresh_item(item.kind, checked);
            ni.tight = item.tight;
            ni.number = item.number + 1;
            tail_path[d] = Container::Item(ni.clone());
            new_item = Some((d, item.id, ni));
        }
        let mut tail = self.doc.new_block(tail_kind, tail_path, b.inline.slice(cut_b..len));
        head.split_times(&mut tail);
        let tail_id = tail.id;
        let segs = vec![
            Seg { from: b.id, lo: 0, hi: cut_a, to: b.id, at: 0 },
            Seg { from: b.id, lo: cut_b, hi: len, to: tail_id, at: 0 },
        ];
        self.replace_blocks(steps, ix, 1, vec![head, tail], segs);
        if let Some((d, old, ni)) = new_item {
            self.reparent(steps, ix + 2, old, d, Some(Container::Item(ni.continuation())));
        }
        self.sel = Selection::caret(Position { block: tail_id, offset: 0 });
    }

    // ---------------------------------------------------------------- deleting

    pub fn delete_backward(&mut self, now: Instant) {
        if self.give_back() {
            return;
        }
        let intent = if self.sel.is_collapsed() { EditIntent::Backspace } else { EditIntent::Other };
        self.run(intent, now, |ed, steps| {
            if !ed.sel.is_collapsed() {
                ed.delete_selection(steps);
                return;
            }
            let p = ed.sel.head;
            let ix = ed.ix(p.block);
            let b = ed.doc.blocks[ix].clone();
            if b.kind.is_atomic() {
                return ed.remove_atomic(steps, ix, false);
            }
            if p.offset > 0 {
                let prev = prev_stop(&b.inline.text, p.offset);
                ed.text_step(steps, p.block, prev..p.offset, Inline::default());
                ed.sel = Selection::caret(Position { block: p.block, offset: prev });
                return;
            }
            if let BlockKind::Note(label) = &b.kind {
                return ed.backspace_at_note(steps, ix, &crate::notes::note_key(label));
            }
            if b.kind.is_premise() {
                return ed.update_block(steps, ix, |nb| nb.kind = BlockKind::Paragraph);
            }
            // At the start of a block: first remove the list bullet or quote (Word), then merge.
            if b.kind.is_textual() {
                if let Some((d, item)) = item_depth(&b.path)
                    && item.first
                {
                    return ed.unbullet(steps, ix, d, item.id);
                }
                if matches!(b.path.last(), Some(Container::Quote { .. })) {
                    return ed.update_block(steps, ix, |nb| {
                        nb.path.pop();
                    });
                }
            }
            if ix == 0 {
                if b.kind != BlockKind::Paragraph && b.kind.is_textual() {
                    ed.update_block(steps, ix, |nb| nb.kind = BlockKind::Paragraph);
                }
                return;
            }
            ed.join(steps, ix - 1, ix, true);
        });
    }

    pub fn delete_forward(&mut self, now: Instant) {
        let intent = if self.sel.is_collapsed() { EditIntent::DeleteForward } else { EditIntent::Other };
        self.run(intent, now, |ed, steps| {
            if !ed.sel.is_collapsed() {
                ed.delete_selection(steps);
                return;
            }
            let p = ed.sel.head;
            let ix = ed.ix(p.block);
            let b = ed.doc.blocks[ix].clone();
            if b.kind.is_atomic() {
                return ed.remove_atomic(steps, ix, true);
            }
            if p.offset < b.inline.len() {
                let next = next_stop(&b.inline.text, p.offset);
                ed.text_step(steps, p.block, p.offset..next, Inline::default());
                return;
            }
            if ix + 1 < ed.doc.blocks.len() {
                ed.join(steps, ix, ix + 1, false);
            }
        });
    }

    /// Backspace at the start of an item's first leaf: the leaf (and the rest of its item) joins
    /// the previous sibling item as continuation content, or leaves the list if there is none.
    fn unbullet(&mut self, steps: &mut Vec<Step>, ix: usize, d: usize, x: ContainerId) {
        let b = &self.doc.blocks[ix];
        let sibling = ix.checked_sub(1).and_then(|j| {
            let pp = &self.doc.blocks[j].path;
            match pp.get(d) {
                Some(Container::Item(y)) if y.id != x && super::same_instances(&pp[..d], &b.path[..d]) => Some(y.continuation()),
                _ => None,
            }
        });
        self.reparent(steps, ix, x, d, sibling.map(Container::Item));
        self.sel = Selection::caret(self.snap(self.sel.head));
    }

    /// Caret on a Rule or Raw block: Backspace/Delete removes it.
    fn remove_atomic(&mut self, steps: &mut Vec<Step>, ix: usize, forward: bool) {
        let n = self.doc.blocks.len();
        if n == 1 {
            let nb = self.doc.new_block(BlockKind::Paragraph, Vec::new(), Inline::default());
            let id = nb.id;
            self.replace_blocks(steps, 0, 1, vec![nb], vec![]);
            self.sel = Selection::caret(Position { block: id, offset: 0 });
            return;
        }
        let caret = if forward && ix + 1 < n || ix == 0 {
            Position { block: self.doc.blocks[ix + 1].id, offset: 0 }
        } else {
            let pb = &self.doc.blocks[ix - 1];
            Position { block: pb.id, offset: if pb.kind.is_atomic() { 0 } else { pb.inline.len() } }
        };
        self.replace_blocks(steps, ix, 1, vec![], vec![]);
        self.sel = Selection::caret(caret);
    }

    /// Joins block `b` (= a + 1) into block `a`: Backspace at the start of `b` or Delete at the
    /// end of `a`. Rule/Raw neighbours are selected first (one more press removes them); Code
    /// does not merge with text (the caret moves instead); an empty paragraph is simply removed.
    fn join(&mut self, steps: &mut Vec<Step>, a: usize, b: usize, backward: bool) {
        let (ab, bb) = (self.doc.blocks[a].clone(), self.doc.blocks[b].clone());
        if ab.kind.is_note() || bb.kind.is_note() {
            // A note joins nothing. An empty paragraph after it can go.
            if backward && bb.inline.is_empty() {
                self.replace_blocks(steps, b, 1, vec![], vec![]);
                self.sel = Selection::caret(Position { block: ab.id, offset: ab.inline.len() });
            }
            return;
        }
        let other = if backward { &ab } else { &bb };
        if other.kind.is_atomic() {
            self.sel = Selection::caret(Position { block: other.id, offset: 0 });
            return;
        }
        let mergeable = (ab.kind.is_textual() && bb.kind.is_textual()) || (ab.kind.is_code() && bb.kind.is_code());
        if !mergeable {
            if bb.kind.is_textual() && bb.inline.is_empty() {
                self.replace_blocks(steps, b, 1, vec![], vec![]);
                self.sel = Selection::caret(Position { block: ab.id, offset: ab.inline.len() });
            } else if ab.kind.is_textual() && ab.inline.is_empty() {
                self.replace_blocks(steps, a, 1, vec![], vec![]);
                self.sel = Selection::caret(Position { block: bb.id, offset: 0 });
            } else {
                // Moving the caret is the whole effect (Word moves into a table cell the same way).
                self.sel = Selection::caret(if backward {
                    Position { block: ab.id, offset: ab.inline.len() }
                } else {
                    Position { block: bb.id, offset: 0 }
                });
            }
            return;
        }
        if ab.kind.is_textual() && ab.inline.is_empty() && ab.kind == BlockKind::Paragraph && bb.kind != BlockKind::Paragraph {
            // Removing the empty paragraph above keeps this block's style (Word).
            self.replace_blocks(steps, a, 1, vec![], vec![]);
            self.sel = Selection::caret(Position { block: bb.id, offset: 0 });
            return;
        }
        let off = ab.inline.len();
        let mut merged = self.touched(&ab);
        if ab.kind.is_code() {
            merged.inline.append(&Inline::plain("\n"));
        }
        let at = merged.inline.len();
        merged.inline.append(&bb.inline);
        merged.times = crate::times::joined(&ab.times, &bb.times);
        if matches!(merged.kind, BlockKind::Title | BlockKind::Heading(_)) {
            merged.inline.text = merged.inline.text.replace('\n', " ");
        }
        let segs = vec![
            Seg { from: ab.id, lo: 0, hi: off, to: ab.id, at: 0 },
            Seg { from: bb.id, lo: 0, hi: bb.inline.len(), to: ab.id, at },
        ];
        // If `b` opened an item, the rest of that item now continues `a`'s item at that depth (or
        // leaves the list).
        let opened: Vec<(usize, ContainerId)> = bb
            .path
            .iter()
            .enumerate()
            .filter_map(|(d, c)| match c {
                Container::Item(it) if it.first => Some((d, it.id)),
                _ => None,
            })
            .collect();
        self.replace_blocks(steps, a, 2, vec![merged], segs);
        for (d, x) in opened {
            let into = match ab.path.get(d) {
                Some(Container::Item(y)) if super::same_instances(&ab.path[..d], &bb.path[..d]) => {
                    Some(Container::Item(y.continuation()))
                }
                _ => None,
            };
            self.reparent(steps, a + 1, x, d, into);
        }
        self.sel = Selection::caret(Position { block: ab.id, offset: at });
    }

    // ---------------------------------------------------------------- formatting

    pub fn mark_active(&self, mark: Marks) -> bool {
        if self.sel.is_collapsed() {
            let p = self.sel.head;
            let style = self.pending.clone().unwrap_or_else(|| self.doc.blocks[self.ix(p.block)].inline.typing_style(p.offset));
            return style.marks.contains(mark);
        }
        let ranges: Vec<_> = self
            .selected_ranges()
            .into_iter()
            .filter(|(id, r)| !r.is_empty() && self.doc.block(*id).is_some_and(|b| b.kind.is_textual()))
            .collect();
        !ranges.is_empty() && ranges.iter().all(|(id, r)| self.doc.blocks[self.ix(*id)].inline.all_have(r.clone(), mark))
    }

    pub fn toggle_mark(&mut self, mark: Marks, now: Instant) {
        if self.sel.is_collapsed() {
            let p = self.sel.head;
            let b = &self.doc.blocks[self.ix(p.block)];
            if !b.kind.is_textual() {
                return;
            }
            let mut st = self.pending.clone().unwrap_or_else(|| b.inline.typing_style(p.offset));
            st.marks = st.marks.with(mark, !st.marks.contains(mark));
            self.pending = Some(st);
            // Text typed with the new style is its own undo step.
            self.history.barrier();
            return;
        }
        let on = !self.mark_active(mark);
        self.run(EditIntent::Other, now, |ed, steps| {
            for (id, range) in ed.selected_ranges() {
                let b = &ed.doc.blocks[ed.ix(id)];
                if range.is_empty() || !b.kind.is_textual() {
                    continue;
                }
                let restyled = b.inline.restyled(range.clone(), |s| Style { marks: s.marks.with(mark, on), ..s.clone() });
                if restyled != b.inline.slice(range.clone()) {
                    ed.text_step(steps, id, range, restyled);
                }
            }
        });
        self.history.barrier();
    }

    /// Paragraph style for every block touched by the selection (Normal, Title, Heading 1..3).
    /// Title only applies in the title slot of a TitleFirst essay; headings do not apply to task
    /// items (their checkbox would be lost); Rule, Raw and Code blocks are skipped.
    pub fn set_block_kind(&mut self, kind: BlockKind, now: Instant) {
        self.run(EditIntent::Other, now, |ed, steps| {
            let slot = ed.doc.title_slot();
            for (id, _) in ed.selected_ranges() {
                let ix = ed.ix(id);
                let b = &ed.doc.blocks[ix];
                if !b.kind.is_textual() || b.kind.is_note() || b.kind == kind {
                    continue;
                }
                let task = b.list_item().is_some_and(|i| i.checked.is_some());
                let ok = match kind {
                    BlockKind::Title => ix == slot && b.path.is_empty() && ed.doc.heading_map == HeadingMap::TitleFirst,
                    BlockKind::Heading(_) => !task,
                    _ => true,
                };
                if !ok {
                    continue;
                }
                let kind = kind.clone();
                ed.update_block(steps, ix, |nb| {
                    nb.kind = kind.clone();
                    if kind != BlockKind::Paragraph {
                        nb.inline.text = nb.inline.text.replace('\n', " ");
                    }
                });
            }
        });
    }

    pub fn toggle_list(&mut self, choice: ListChoice, now: Instant) {
        let (kind, checked) = match choice {
            ListChoice::Bulleted => (ListKind::Bullet(b'-'), None),
            ListChoice::Numbered => (ListKind::Ordered(b'.'), None),
            ListChoice::Checklist => (ListKind::Bullet(b'-'), Some(false)),
        };
        // A continuation leaf has no checkbox of its own: it matches on the list kind alone.
        let matches = |b: &Block| {
            b.list_item().is_some_and(|i| {
                std::mem::discriminant(&i.kind) == std::mem::discriminant(&kind)
                    && (!i.first || i.checked.is_some() == checked.is_some())
            })
        };
        let ids: Vec<BlockId> = self.selected_ranges().into_iter().map(|(id, _)| id).collect();
        let textual: Vec<BlockId> = ids.iter().copied().filter(|id| self.doc.block(*id).is_some_and(|b| b.kind.is_textual() && !b.kind.is_note())).collect();
        if textual.is_empty() {
            return;
        }
        let all = textual.iter().all(|id| self.doc.block(*id).is_some_and(|b| matches(b)));
        self.run(EditIntent::Other, now, |ed, steps| {
            if all {
                // Off: each selected item leaves its list, whole (its children move out a level).
                let mut items: Vec<(ContainerId, usize)> = Vec::new();
                for id in &textual {
                    if let Some((d, item)) = item_depth(&ed.doc.blocks[ed.ix(*id)].path)
                        && !items.iter().any(|(x, _)| *x == item.id)
                    {
                        items.push((item.id, d));
                    }
                }
                for (x, d) in items {
                    let Some(mut j) = ed.doc.blocks.iter().position(|b| b.path.get(d).map(Container::id) == Some(x)) else {
                        continue;
                    };
                    while j > 0 && ed.doc.blocks[j - 1].path.get(d).map(Container::id) == Some(x) {
                        j -= 1;
                    }
                    ed.reparent(steps, j, x, d, None);
                }
                return;
            }
            // On: items the selection touches change kind (every leaf of each item, at every
            // depth, so ancestors stay consistent); other leaves become new items numbered from 1.
            let mut converted: HashMap<ContainerId, ListItem> = HashMap::new();
            for id in textual {
                let ix = ed.ix(id);
                let b = ed.doc.blocks[ix].clone();
                match item_depth(&b.path) {
                    Some((d, item)) => {
                        if converted.contains_key(&item.id) {
                            continue;
                        }
                        let ni = ListItem { kind, checked, number: 1, ..item.clone() };
                        converted.insert(item.id, ni.clone());
                        let mut j = ix;
                        // The item's own leaves (first leaf may precede the selection start).
                        while j > 0 && ed.doc.blocks[j - 1].path.get(d).map(Container::id) == Some(item.id) {
                            j -= 1;
                        }
                        while j < ed.doc.blocks.len() && ed.doc.blocks[j].path.get(d).map(Container::id) == Some(item.id) {
                            let ni = ni.clone();
                            ed.update_block(steps, j, |nb| {
                                let last = d + 1 == nb.path.len();
                                if let Container::Item(it) = &mut nb.path[d] {
                                    let first = it.first;
                                    *it = if first { ni } else { ni.continuation() };
                                    if !(first && last && nb.kind == BlockKind::Paragraph) {
                                        it.checked = None;
                                    }
                                }
                            });
                            j += 1;
                        }
                    }
                    None => {
                        let plain = b.kind == BlockKind::Paragraph || b.kind.is_premise();
                        let ni = ed.fresh_item(kind, if plain { checked } else { None });
                        ed.update_block(steps, ix, |nb| {
                            if plain {
                                nb.kind = BlockKind::Paragraph;
                            }
                            nb.path.push(Container::Item(ni));
                        });
                    }
                }
            }
        });
    }

    /// Tab. In a list item: nest it (and its sub-items) under the previous sibling item. In a
    /// paragraph: move the line in (`indent.rs`). Returns false when Tab has no meaning here (in a
    /// heading, or in the first item of a list); the view then lets the key propagate.
    pub fn indent(&mut self, now: Instant) -> bool {
        let ids: Vec<BlockId> = self.selected_ranges().into_iter().map(|(id, _)| id).collect();
        let mut any = false;
        self.run(EditIntent::Other, now, |ed, steps| {
            any = ed.indent_lines(steps);
            for id in ids {
                let ix = ed.ix(id);
                let b = ed.doc.blocks[ix].clone();
                let Some((d, mine)) = item_depth(&b.path) else { continue };
                if !mine.first || ix == 0 {
                    continue;
                }
                let prev = &ed.doc.blocks[ix - 1];
                let parent = match prev.path.get(d) {
                    Some(Container::Item(y)) if y.id != mine.id && super::same_instances(&prev.path[..d], &b.path[..d]) => y.continuation(),
                    _ => continue,
                };
                // Joining an existing nested list keeps its numbering; a new one starts at 1.
                let joins = matches!(prev.path.get(d + 1), Some(Container::Item(z)) if z.kind == mine.kind);
                let x = mine.id;
                let mut j = ix;
                while j < ed.doc.blocks.len() && ed.doc.blocks[j].path.get(d).map(Container::id) == Some(x) {
                    let parent = parent.clone();
                    let first_leaf = j == ix;
                    ed.update_block(steps, j, |nb| {
                        if first_leaf
                            && !joins
                            && let Container::Item(it) = &mut nb.path[d]
                        {
                            it.number = 1;
                        }
                        nb.path.insert(d, Container::Item(parent));
                    });
                    j += 1;
                }
                any = true;
            }
        });
        any
    }

    /// Shift+Tab in a list item: one level out, or out of the list. In a paragraph: the line that
    /// was moved in goes back. Returns false when there was neither.
    pub fn outdent(&mut self, now: Instant) -> bool {
        let ids: Vec<BlockId> = self.selected_ranges().into_iter().map(|(id, _)| id).collect();
        let mut any = false;
        self.run(EditIntent::Other, now, |ed, steps| {
            let moved = ed.outdent_lines(steps);
            any = !moved.is_empty();
            for id in ids.into_iter().filter(|id| !moved.contains(id)) {
                let ix = ed.ix(id);
                if ed.doc.blocks[ix].list_item().is_some() {
                    ed.outdent_at(steps, ix);
                    any = true;
                }
            }
        });
        any
    }

    fn outdent_at(&mut self, steps: &mut Vec<Step>, ix: usize) {
        let b = self.doc.blocks[ix].clone();
        let Some((d, x)) = item_depth(&b.path) else { return };
        let x = x.clone();
        if !x.first {
            // A continuation leaf leaves the item, with the rest of the item.
            return self.reparent(steps, ix, x.id, d, None);
        }
        match d.checked_sub(1).map(|k| &b.path[k]) {
            Some(Container::Item(y)) => {
                // Nested: X becomes a sibling after its parent Y; the rest of Y (later siblings,
                // Y's trailing paragraphs) moves into X, as Markdown would read it.
                let y = y.id;
                let mut j = ix;
                while j < self.doc.blocks.len() && self.doc.blocks[j].path.get(d - 1).map(Container::id) == Some(y) {
                    let own = self.doc.blocks[j].path.get(d).map(Container::id) == Some(x.id);
                    let xc = Container::Item(x.continuation());
                    self.update_block(steps, j, |nb| {
                        if own {
                            nb.path.remove(d - 1);
                        } else {
                            nb.path[d - 1] = xc;
                        }
                    });
                    j += 1;
                }
            }
            _ => self.reparent(steps, ix, x.id, d, None),
        }
    }

    // ---------------------------------------------------------------- programmatic inserts

    /// Inserts whole blocks at `at` as ONE undo step. `at` may be stale (it is resolved). Splits
    /// the block when `at` is inside its text. Inserted blocks inherit the list items around the
    /// insertion point (not quotes: a quotation inserted in a quote starts a new one). Fragment
    /// container ids are renamed. Does not depend on focus; the caret ends after the content.
    pub fn insert_blocks_at(&mut self, at: Position, new: Vec<(BlockKind, Vec<Container>, Inline)>, now: Instant) -> Position {
        let at = self.resolve(at);
        self.history.barrier();
        self.sel = Selection::caret(at);
        if new.is_empty() {
            return at;
        }
        self.run(EditIntent::Other, now, |ed, steps| ed.insert_fragment_in(steps, at, new));
        self.history.barrier();
        self.sel.head
    }

    /// Body of `insert_blocks_at` inside an open transaction (paste reuses it after deleting the
    /// selection, so the whole paste is one undo step).
    fn insert_blocks_in(&mut self, steps: &mut Vec<Step>, at: Position, new: Vec<(BlockKind, Vec<Container>, Inline)>) {
        let ed = self;
        {
            let ix = ed.ix(at.block);
            let b = ed.doc.blocks[ix].clone();
            let len = b.inline.len();
            let after_whole = b.kind == BlockKind::Title || b.kind.is_atomic() || at.offset >= len;
            let (insert_at, prefix) = if after_whole {
                (ix + 1, b.path.clone())
            } else if at.offset == 0 {
                // Before b: inside only what b continues from its predecessor.
                let k = if ix > 0 { super::common_prefix(&ed.doc.blocks[ix - 1].path, &b.path) } else { 0 };
                (ix, b.path[..k].to_vec())
            } else {
                // Split, and keep the tail in the same containers (a continuation leaf).
                let cut = at.offset;
                let mut head = ed.touched(&b);
                head.inline = b.inline.slice(0..cut);
                let t = &b.inline.text;
                let ca = t[..cut].trim_end_matches([' ', '\t']).len();
                let cb = len - t[cut..].trim_start_matches([' ', '\t']).len();
                head.inline = b.inline.slice(0..ca);
                let tail_kind = if b.kind == BlockKind::Title { BlockKind::Paragraph } else { b.kind.clone() };
                let mut tail = ed.doc.new_block(tail_kind, super::continuation_path(&b.path), b.inline.slice(cb..len));
                head.split_times(&mut tail);
                let tid = tail.id;
                let segs = vec![Seg { from: b.id, lo: 0, hi: ca, to: b.id, at: 0 }, Seg { from: b.id, lo: cb, hi: len, to: tid, at: 0 }];
                ed.replace_blocks(steps, ix, 1, vec![head, tail], segs);
                (ix + 1, b.path.clone())
            };
            // Inherit list items only, up to the first quote.
            let keep = prefix.iter().position(Container::is_quote).unwrap_or(prefix.len());
            let prefix = super::continuation_path(&prefix[..keep]);
            let mut rename: HashMap<ContainerId, ContainerId> = HashMap::new();
            let blocks: Vec<Block> = new
                .into_iter()
                .map(|(k, p, i)| {
                    let mut path = prefix.clone();
                    for mut c in p {
                        let old = c.id();
                        let nid = if old == ContainerId(0) {
                            ed.doc.fresh_cid()
                        } else {
                            *rename.entry(old).or_insert_with(|| ed.doc.fresh_cid())
                        };
                        c.set_id(nid);
                        path.push(c);
                    }
                    let mut i = i;
                    if matches!(k, BlockKind::Title | BlockKind::Heading(_)) {
                        i.text = i.text.replace('\n', " ");
                    }
                    let k = if k == BlockKind::Title { BlockKind::Heading(1) } else { k };
                    ed.doc.new_block(k, path, i)
                })
                .collect();
            let last = blocks.last().map(|b| Position { block: b.id, offset: if b.kind.is_atomic() { 0 } else { b.inline.len() } });
            ed.replace_blocks(steps, insert_at, 0, blocks, vec![]);
            if let Some(last) = last {
                ed.sel = Selection::caret(last);
            }
        }
    }

    /// Inserts inline content (a citation, a short quote) at `at` as one undo step. `at` may be
    /// stale. Citation text (`[@key]`) becomes a citation atom.
    pub fn insert_inline_at(&mut self, at: Position, inline: Inline, now: Instant) -> Position {
        let at = self.resolve(at);
        self.history.barrier();
        self.sel = Selection::caret(at);
        let inline = markdown::citations_to_atoms(&inline);
        self.run(EditIntent::Other, now, |ed, steps| ed.insert_inline_in(steps, at, inline));
        self.history.barrier();
        self.sel.head
    }

    /// Body of `insert_inline_at` inside an open transaction.
    fn insert_inline_in(&mut self, steps: &mut Vec<Step>, at: Position, inline: Inline) {
        let ed = self;
        let b = &ed.doc.blocks[ed.ix(at.block)];
        if b.kind.is_atomic() {
            return ed.paragraph_after_atomic(steps, inline);
        }
        let mut inline = inline;
        if b.kind.is_note() {
            inline = notes::without_marks(&inline);
        }
        if b.kind.is_code() {
            inline = Inline::plain(&inline.source_text());
        } else if b.kind != BlockKind::Paragraph {
            inline.text = inline.text.replace('\n', " ");
        }
        let len = inline.len();
        ed.text_step(steps, at.block, at.offset..at.offset, inline);
        ed.sel = Selection::caret(Position { block: at.block, offset: at.offset + len });
    }

    // ---------------------------------------------------------------- IME compositions

    /// Starts (or continues) a composition group. Every Composition-intent transaction until
    /// `end_composition` belongs to it.
    pub fn begin_composition(&mut self) -> u64 {
        if let Some(g) = self.composing {
            return g;
        }
        let g = self.next_group;
        self.next_group += 1;
        self.composing = Some(g);
        self.history.barrier();
        g
    }

    pub fn is_composing(&self) -> bool {
        self.composing.is_some()
    }

    /// Ends the composition: its transactions become one undo step, or none if the composition
    /// left the text as it was (cancelled with Esc).
    pub fn end_composition(&mut self) {
        let Some(g) = self.composing.take() else { return };
        let undo = &mut self.history.undo;
        let k = undo.iter().rposition(|t| t.group != Some(g)).map_or(0, |i| i + 1);
        if k >= undo.len() {
            return;
        }
        let mut rest = undo.split_off(k);
        let mut first = rest.remove(0);
        for tx in rest {
            first.steps.extend(tx.steps);
            first.after = tx.after;
            first.time = tx.time;
        }
        first.intent = EditIntent::Other;
        first.group = None;
        if let Some((block, dirty)) = self.net_empty(&first) {
            let rev = self.doc.fresh_rev();
            if let Some(ix) = self.doc.index_of(block) {
                self.doc.blocks[ix].dirty = dirty;
                self.doc.blocks[ix].rev = rev;
            }
        } else {
            self.history.undo.push(first);
        }
        self.history.barrier();
    }

    /// `Some((block, original dirty flag))` when `tx` only edited one block's text and left it as
    /// it was.
    fn net_empty(&self, tx: &Transaction) -> Option<(BlockId, bool)> {
        let Some(Step::Text { block, dirty, .. }) = tx.steps.first() else { return None };
        if !tx.steps.iter().all(|s| matches!(s, Step::Text { block: b, .. } | Step::Times { block: b, .. } if b == block)) {
            return None;
        }
        let cur = self.doc.block(*block)?;
        let (mut inl, mut times) = (cur.inline.clone(), &cur.times);
        for s in tx.steps.iter().rev() {
            match s {
                Step::Text { at, removed, inserted, .. } => drop(inl.replace(*at..*at + inserted.len(), removed)),
                Step::Times { removed, .. } => times = removed,
                _ => {}
            }
        }
        (inl == cur.inline && *times == cur.times).then_some((*block, dirty.0))
    }

    // ---------------------------------------------------------------- undo

    pub fn undo(&mut self) -> bool {
        self.end_composition();
        let Some(tx) = self.history.undo.pop() else { return false };
        for s in tx.steps.iter().rev() {
            self.apply_step(&s.inverted());
        }
        self.sel = Selection { anchor: self.snap(tx.before.anchor), head: self.snap(tx.before.head) };
        self.history.redo.push(tx);
        self.history.barrier();
        self.pending = None;
        true
    }

    pub fn redo(&mut self) -> bool {
        self.end_composition();
        let Some(tx) = self.history.redo.pop() else { return false };
        for s in &tx.steps {
            self.apply_step(s);
        }
        self.sel = Selection { anchor: self.snap(tx.after.anchor), head: self.snap(tx.after.head) };
        self.history.undo.push(tx);
        self.history.barrier();
        self.pending = None;
        true
    }

    // ---------------------------------------------------------------- layout-free movement

    fn prev_pos(&self, p: Position) -> Position {
        let ix = self.ix(p.block);
        if p.offset > 0 {
            return Position { block: p.block, offset: prev_stop(&self.doc.blocks[ix].inline.text, p.offset) };
        }
        match ix.checked_sub(1) {
            Some(j) => self.snap(Position { block: self.doc.blocks[j].id, offset: usize::MAX }),
            None => p,
        }
    }

    fn next_pos(&self, p: Position) -> Position {
        let ix = self.ix(p.block);
        let b = &self.doc.blocks[ix];
        if p.offset < b.inline.len() && !b.kind.is_atomic() {
            return Position { block: p.block, offset: next_stop(&b.inline.text, p.offset) };
        }
        match self.doc.blocks.get(ix + 1) {
            Some(n) => Position { block: n.id, offset: 0 },
            None => p,
        }
    }

    fn move_to(&mut self, head: Position, extend: bool) {
        let anchor = if extend { self.sel.anchor } else { head };
        self.set_selection(Selection { anchor, head });
    }

    pub fn move_left(&mut self, extend: bool) {
        if !extend && !self.sel.is_collapsed() {
            let (s, _) = self.ordered();
            return self.move_to(s, false);
        }
        let h = self.prev_pos(self.sel.head);
        self.move_to(h, extend);
    }

    pub fn move_right(&mut self, extend: bool) {
        if !extend && !self.sel.is_collapsed() {
            let (_, e) = self.ordered();
            return self.move_to(e, false);
        }
        let h = self.next_pos(self.sel.head);
        self.move_to(h, extend);
    }

    pub fn move_word_left(&mut self, extend: bool) {
        let p = self.sel.head;
        let h = if p.offset == 0 {
            self.prev_pos(p)
        } else {
            Position { block: p.block, offset: prev_word(&self.doc.blocks[self.ix(p.block)].inline.text, p.offset) }
        };
        self.move_to(h, extend);
    }

    pub fn move_word_right(&mut self, extend: bool) {
        let p = self.sel.head;
        let b = &self.doc.blocks[self.ix(p.block)];
        let h = if p.offset == b.inline.len() || b.kind.is_atomic() {
            self.next_pos(p)
        } else {
            Position { block: p.block, offset: next_word(&b.inline.text, p.offset) }
        };
        self.move_to(h, extend);
    }

    pub fn select_all(&mut self) {
        let first = &self.doc.blocks[0];
        let last = &self.doc.blocks[self.doc.blocks.len() - 1];
        self.set_selection(Selection {
            anchor: Position { block: first.id, offset: 0 },
            head: Position { block: last.id, offset: last.inline.len() },
        });
    }

    // ---------------------------------------------------------------- quote, links, tasks

    /// True when every block touched by the selection is inside a block quote.
    pub fn in_quote(&self) -> bool {
        let ranges = self.selected_ranges();
        let mut blocks = ranges.iter().filter_map(|(id, _)| self.doc.block(*id)).filter(|b| !b.kind.is_note()).peekable();
        blocks.peek().is_some() && blocks.all(|b| b.path.first().is_some_and(Container::is_quote))
    }

    /// Block quote toggle (one undo step). On: the touched blocks, extended to whole top-level
    /// items so a list item is never split, move into one new quote. Off (every touched block is
    /// already quoted): the outermost quote is removed from them; `normalize` splits the rest.
    pub fn toggle_quote(&mut self, now: Instant) {
        let ids = self.selected_ranges().into_iter().map(|(id, _)| id);
        let ids: Vec<BlockId> = ids.filter(|id| self.doc.block(*id).is_some_and(|b| !b.kind.is_note())).collect();
        let (Some(first), Some(last)) = (ids.first(), ids.last()) else { return };
        let n = self.doc.blocks.len();
        let (mut si, mut ei) = (self.ix(*first), self.ix(*last));
        let off = self.in_quote();
        let depth = if off { 1 } else { 0 };
        let same = |a: &Block, b: &Block| a.path.get(depth).zip(b.path.get(depth)).is_some_and(|(x, y)| x.id() == y.id());
        while si > 0 && same(&self.doc.blocks[si - 1], &self.doc.blocks[si]) {
            si -= 1;
        }
        while ei + 1 < n && same(&self.doc.blocks[ei], &self.doc.blocks[ei + 1]) {
            ei += 1;
        }
        self.run(EditIntent::Other, now, |ed, steps| {
            let q = Container::Quote { id: ed.doc.fresh_cid() };
            for i in si..=ei {
                if ed.doc.blocks[i].kind.is_note() {
                    continue;
                }
                let q = q.clone();
                ed.update_block(steps, i, |b| {
                    if off {
                        b.path.remove(0);
                    } else {
                        b.path.insert(0, q);
                        if b.kind == BlockKind::Title {
                            b.kind = BlockKind::Paragraph;
                        }
                    }
                });
            }
        });
        self.history.barrier();
    }

    /// The link under the caret (or at the selection start): its block, byte range and target.
    pub fn link_at_caret(&self) -> Option<(BlockId, Range<usize>, Arc<Link>)> {
        let (s, _) = self.ordered();
        let b = self.doc.block(s.block)?;
        b.inline.link_range_at(s.offset).map(|(r, l)| (s.block, r, l))
    }

    /// Ctrl+K result (one undo step). `Some(url)` links the selection, or edits the link under
    /// the caret, or (caret outside a link) inserts the address as linked text. `None` (or an
    /// empty url) removes the link from the selection or the link under the caret.
    pub fn set_link(&mut self, url: Option<&str>, now: Instant) {
        let link = url
            .map(str::trim)
            .filter(|u| !u.is_empty())
            .map(|u| Arc::new(Link { url: u.to_string(), title: String::new(), kind: LinkKind::Inline }));
        // Markdown has no footnote mark inside a link.
        let is_mark = |s: &Style| s.atom.as_deref().and_then(crate::notes::mark_label).is_some();
        let relink = |s: &Style| if is_mark(s) { s.clone() } else { Style { link: link.clone(), ..s.clone() } };
        if self.sel.is_collapsed() {
            let p = self.sel.head;
            let b = &self.doc.blocks[self.ix(p.block)];
            if !b.kind.is_textual() {
                return;
            }
            if let Some((r, _)) = b.inline.link_range_at(p.offset) {
                let restyled = b.inline.restyled(r.clone(), relink);
                self.run(EditIntent::Other, now, |ed, steps| ed.text_step(steps, p.block, r, restyled));
            } else if let Some(l) = &link {
                let mut st = b.inline.typing_style(p.offset);
                st.link = Some(l.clone());
                let inl = Inline::styled(&l.url, st);
                let len = inl.len();
                self.run(EditIntent::Other, now, |ed, steps| {
                    ed.text_step(steps, p.block, p.offset..p.offset, inl);
                    ed.sel = Selection::caret(Position { block: p.block, offset: p.offset + len });
                });
            }
        } else {
            self.run(EditIntent::Other, now, |ed, steps| {
                for (id, range) in ed.selected_ranges() {
                    let b = &ed.doc.blocks[ed.ix(id)];
                    if range.is_empty() || !b.kind.is_textual() {
                        continue;
                    }
                    let restyled = b.inline.restyled(range.clone(), relink);
                    if restyled != b.inline.slice(range.clone()) {
                        ed.text_step(steps, id, range, restyled);
                    }
                }
            });
        }
        self.history.barrier();
    }

    /// Ticks or clears the checkbox of the task item whose first leaf is `block` (one undo step).
    /// Returns false when `block` is not a task item.
    pub fn toggle_checked_at(&mut self, block: BlockId, now: Instant) -> bool {
        let Some(ix) = self.doc.index_of(block) else { return false };
        let Some(Container::Item(it)) = self.doc.blocks[ix].path.last() else { return false };
        let Some(c) = it.checked else { return false };
        self.run(EditIntent::Other, now, |ed, steps| {
            ed.update_block(steps, ix, |b| {
                if let Some(Container::Item(i)) = b.path.last_mut() {
                    i.checked = Some(!c);
                }
            })
        });
        self.history.barrier();
        true
    }

    // ---------------------------------------------------------------- clipboard and find

    /// The selection as a Markdown fragment (Copy's rich form; `parse_fragment` reads it back).
    /// Empty when the selection is collapsed.
    pub fn selection_markdown(&self) -> String {
        if self.sel.is_collapsed() {
            return String::new();
        }
        let ranges = self.selected_ranges();
        let count = ranges.len();
        let mut blocks = Vec::new();
        let mut link_first = false;
        for (k, (id, r)) in ranges.into_iter().enumerate() {
            let Some(b) = self.doc.block(id) else { continue };
            // An atomic block where the selection ends is not covered (§ delete_selection).
            if b.kind.is_atomic() && k + 1 == count && count > 1 {
                continue;
            }
            let mut nb = b.clone();
            if b.kind.is_premise() && (r.start > 0 || count == 1 && r.end < b.inline.len()) {
                // A part of a premise is only words.
                nb.kind = BlockKind::Paragraph;
            }
            let words = |text: &str| crate::times::has_words(text);
            let part = words(&b.inline.text[..r.start]) || count == 1 && words(&b.inline.text[r.end..]);
            if !b.kind.is_atomic() {
                // Reference links would lose their definitions: write them inline.
                let within = r.start > 0;
                nb.inline = b.inline.slice(r).with_inline_links();
                link_first |= within && nb.kind.takes_times() && crate::times::opening(&nb.inline).is_some();
            }
            if part || !nb.has_words() {
                // As are a few words of a paragraph, whenever it was written.
                nb.times.clear();
            }
            nb.dirty = true;
            nb.src = None;
            if nb.kind == BlockKind::Title {
                nb.kind = BlockKind::Heading(1);
            }
            blocks.push(nb);
        }
        if blocks.is_empty() {
            return String::new();
        }
        // The marks bring their notes; words out of a note alone are ordinary text.
        let marks: HashSet<String> = blocks.iter().flat_map(|b| crate::notes::marks_in(&b.inline)).map(|m| m.1).collect();
        let label = |b: &Block| b.note_label().map(crate::notes::note_key);
        for b in blocks.iter_mut().filter(|b| b.kind.is_note()) {
            if label(b).is_none_or(|l| !marks.contains(&l)) {
                b.kind = BlockKind::Paragraph;
            }
        }
        let have: HashSet<String> = blocks.iter().filter_map(label).collect();
        for b in self.doc.blocks.iter().filter(|b| label(b).is_some_and(|l| marks.contains(&l) && !have.contains(&l))) {
            blocks.push(Block { dirty: true, src: None, ..b.clone() });
        }
        let n = blocks.len();
        let mut doc = Document::from_parts(
            blocks,
            Arc::from(""),
            self.doc.next_id,
            self.doc.next_rev,
            self.doc.next_cid,
            HeadingMap::Plain,
            super::Eol::Lf,
            false,
        );
        doc.normalize(0..n);
        let md = markdown::serialize(&doc);
        // A link in a sentence is one of its words. At the beginning it would be taken for a time beside them.
        if link_first && md.starts_with('[') { format!("&#32;{md}") } else { md }
    }

    /// Deletes the selection as one undo step (Cut, after the caller copied it).
    pub fn delete_selection_now(&mut self, now: Instant) {
        if self.sel.is_collapsed() {
            return;
        }
        self.history.barrier();
        self.run(EditIntent::Other, now, |ed, steps| ed.delete_selection(steps));
        self.history.barrier();
    }

    /// Paste of a Markdown fragment (our clipboard form, or Paste Markdown): replaces the
    /// selection, one undo step. A single plain paragraph is inserted inline.
    pub fn paste_markdown(&mut self, md: &str, now: Instant) {
        let mut blocks = markdown::parse_fragment(md);
        if blocks.is_empty() || (blocks.len() == 1 && blocks[0].0 == BlockKind::Paragraph && blocks[0].2.is_empty()) {
            return;
        }
        for (kind, _, inline) in &mut blocks {
            if kind.is_textual() {
                *inline = markdown::citations_to_atoms(inline);
            }
        }
        self.history.barrier();
        self.run(EditIntent::Other, now, |ed, steps| {
            ed.delete_selection(steps);
            let at = ed.sel.head;
            ed.insert_fragment_in(steps, at, blocks);
        });
        self.history.barrier();
    }

    /// Paste of plain text: replaces the selection, each line its own paragraph (Word); Markdown
    /// syntax is not interpreted. One undo step.
    pub fn paste_plain(&mut self, text: &str, now: Instant) {
        if text.is_empty() {
            return;
        }
        self.history.barrier();
        self.insert_text_with(text, EditIntent::Other, now);
        self.history.barrier();
    }

    pub fn active_state(&self) -> ActiveState {
        let mut marks = Marks::NONE;
        for m in Marks::ALL {
            if self.mark_active(m) {
                marks = marks.with(m, true);
            }
        }
        let ix = self.ix(self.sel.head.block);
        let b = &self.doc.blocks[ix];
        let task = b.list_item().is_some_and(|i| i.checked.is_some());
        ActiveState {
            marks,
            block: b.kind.clone(),
            list: b.list_item().map(|i| i.kind),
            task,
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
            title_allowed: ix == self.doc.title_slot() && b.path.is_empty() && self.doc.heading_map == HeadingMap::TitleFirst,
            headings_allowed: b.kind.is_textual() && !b.kind.is_note() && !task,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t0() -> Instant {
        Instant::now()
    }

    fn caret_at(ed: &mut Editor, block_ix: usize, offset: usize) {
        let id = ed.doc.blocks[block_ix].id;
        ed.set_selection(Selection::caret(Position { block: id, offset }));
    }

    #[test]
    fn typing_groups_and_undo_restores_bytes() {
        let src = "# Title\n\nHello world.\n";
        let mut ed = Editor::from_markdown(src);
        caret_at(&mut ed, 1, 5);
        let now = t0();
        for (i, ch) in [",", " ", "d", "e", "a", "r"].iter().enumerate() {
            ed.insert_text(ch, now + Duration::from_millis(50 * i as u64));
        }
        assert_eq!(ed.doc.blocks[1].text(), "Hello, dear world.");
        assert_eq!(ed.history.len(), 1, "typing within 600 ms is one undo group");
        assert!(ed.undo());
        assert_eq!(ed.to_markdown(), src, "undo restores the clean block and its source bytes");
        assert!(ed.redo());
        assert_eq!(ed.doc.blocks[1].text(), "Hello, dear world.");
    }

    #[test]
    fn enter_splits_and_backspace_merges() {
        let mut ed = Editor::from_markdown("## Heading\n\nOne two\n");
        caret_at(&mut ed, 1, 3);
        ed.split_block(t0());
        assert_eq!(ed.doc.blocks.len(), 3);
        assert_eq!(ed.doc.blocks[1].text(), "One");
        assert_eq!(ed.doc.blocks[2].text(), " two");
        assert_eq!(ed.selection().head, Position { block: ed.doc.blocks[2].id, offset: 0 });
        ed.delete_backward(t0());
        assert_eq!(ed.doc.blocks.len(), 2);
        assert_eq!(ed.doc.blocks[1].text(), "One two");
        assert_eq!(ed.selection().head.offset, 3);
        // Enter at the end of a heading makes a Normal paragraph.
        caret_at(&mut ed, 0, 7);
        ed.split_block(t0());
        assert_eq!(ed.doc.blocks[1].kind, BlockKind::Paragraph);
        assert_eq!(ed.doc.blocks[0].kind, BlockKind::Heading(1));
    }

    #[test]
    fn bold_toggle_on_selection_and_pending_style() {
        let mut ed = Editor::from_markdown("make this bold\n");
        let id = ed.doc.blocks[0].id;
        ed.set_selection(Selection { anchor: Position { block: id, offset: 5 }, head: Position { block: id, offset: 9 } });
        ed.toggle_mark(Marks::BOLD, t0());
        assert!(ed.mark_active(Marks::BOLD));
        assert_eq!(ed.to_markdown(), "make **this** bold\n");
        ed.toggle_mark(Marks::BOLD, t0());
        assert_eq!(ed.to_markdown(), "make this bold\n");
        // Collapsed: pending style applies to the next typed text.
        caret_at(&mut ed, 0, 14);
        ed.toggle_mark(Marks::ITALIC, t0());
        assert!(ed.mark_active(Marks::ITALIC), "toolbar shows the pending mark");
        ed.insert_text(" now", t0());
        assert_eq!(ed.to_markdown(), "make this bold *now*\n", "edge whitespace is hoisted out of the mark");
        // `*` between a letter and punctuation cannot open emphasis (CommonMark flanking rules):
        // verify-on-serialize falls back to HTML so the file still reparses to the same marks.
        let mut ed = Editor::from_markdown("bold\n");
        caret_at(&mut ed, 0, 4);
        ed.toggle_mark(Marks::ITALIC, t0());
        ed.insert_text("!", t0());
        let md = ed.to_markdown();
        assert_eq!(md, "bold<em>!</em>\n");
        let back = markdown::parse(&md);
        assert!(back.blocks[0].same_content(&ed.doc.blocks[0]));
    }

    #[test]
    fn lists_enter_tab_and_exit() {
        let mut ed = Editor::from_markdown("- one\n- two\n");
        caret_at(&mut ed, 1, 3);
        ed.split_block(t0());
        ed.insert_text("three", t0());
        assert_eq!(ed.to_markdown(), "- one\n- two\n- three\n");
        assert!(ed.indent(t0()));
        assert_eq!(ed.to_markdown(), "- one\n- two\n  - three\n");
        assert!(ed.outdent(t0()));
        assert_eq!(ed.to_markdown(), "- one\n- two\n- three\n");
        // Enter on an empty item leaves the list.
        let last = ed.doc.blocks.len() - 1;
        caret_at(&mut ed, last, 5);
        ed.split_block(t0());
        ed.split_block(t0());
        ed.insert_text("after", t0());
        assert_eq!(ed.to_markdown(), "- one\n- two\n- three\n\nafter\n");
        // Tab in the first item of a list does nothing (the view lets the key propagate).
        caret_at(&mut ed, 0, 0);
        assert!(!ed.indent(t0()));
    }

    #[test]
    fn enter_in_a_parent_item_gives_the_children_to_the_new_item() {
        let mut ed = Editor::from_markdown("- parent\n  - child\n- next\n");
        caret_at(&mut ed, 0, 6);
        ed.split_block(t0());
        // The new item's empty first paragraph is not written (Markdown cannot store it); its
        // content is the nested list, exactly as the model shows it.
        assert_eq!(ed.to_markdown(), "- parent\n- - child\n- next\n");
        ed.undo();
        assert_eq!(ed.to_markdown(), "- parent\n  - child\n- next\n");
    }

    #[test]
    fn book_insert_is_one_undo_step_and_keeps_bytes_elsewhere() {
        let src = "Intro paragraph.\n\nSecond *paragraph*.\n";
        let mut ed = Editor::from_markdown(src);
        let at = Position { block: ed.doc.blocks[0].id, offset: 5 };
        let quote = (BlockKind::Paragraph, vec![Container::quote()], Inline::plain("To be is to be perceived."));
        ed.insert_blocks_at(at, vec![quote], t0());
        assert_eq!(ed.to_markdown(), "Intro\n\n> To be is to be perceived.\n\nparagraph.\n\nSecond *paragraph*.\n");
        assert!(ed.undo());
        assert_eq!(ed.to_markdown(), src);
    }

    #[test]
    fn cross_block_selection_delete_and_type() {
        let mut ed = Editor::from_markdown("# Alpha\n\nBeta gamma\n\n- delta\n");
        let a = ed.doc.blocks[0].id;
        let c = ed.doc.blocks[2].id;
        ed.set_selection(Selection { anchor: Position { block: a, offset: 2 }, head: Position { block: c, offset: 3 } });
        ed.insert_text("X", t0());
        assert_eq!(ed.doc.blocks.len(), 1);
        assert_eq!(ed.to_markdown(), "# AlXta\n");
        ed.undo();
        assert_eq!(ed.to_markdown(), "# Alpha\n\nBeta gamma\n\n- delta\n");
    }

    #[test]
    fn rule_and_raw_blocks_are_atomic() {
        let src = "Above\n\n---\n\n| a |\n|---|\n\nBelow\n";
        let mut ed = Editor::from_markdown(src);
        // Backspace at the start of "Below" selects the table; a second press removes it.
        caret_at(&mut ed, 3, 0);
        ed.delete_backward(t0());
        assert_eq!(ed.selection().head, Position { block: ed.doc.blocks[2].id, offset: 0 });
        assert_eq!(ed.to_markdown(), src);
        ed.delete_backward(t0());
        assert_eq!(ed.to_markdown(), "Above\n\n---\n\nBelow\n");
        // Typing on the rule makes a paragraph after it.
        caret_at(&mut ed, 1, 3);
        assert_eq!(ed.selection().head.offset, 0, "the only caret offset in a rule is 0");
        ed.insert_text("x", t0());
        assert_eq!(ed.to_markdown(), "Above\n\n---\n\nx\n\nBelow\n");
    }

    #[test]
    fn text_joining_a_code_block_keeps_its_markdown() {
        let mut ed = Editor::from_markdown("```\ncode\n```\n\nsee **this** [site](https://example.com/a) now\n");
        let (c, p) = (ed.doc.blocks[0].id, ed.doc.blocks[1].id);
        ed.set_selection(Selection { anchor: Position { block: c, offset: 4 }, head: Position { block: p, offset: 3 } });
        ed.delete_backward(t0());
        assert_eq!(ed.doc.blocks.len(), 1);
        assert_eq!(ed.doc.blocks[0].text(), "code **this** [site](https://example.com/a) now");
        ed.undo();
        assert_eq!(ed.to_markdown(), "```\ncode\n```\n\nsee **this** [site](https://example.com/a) now\n");
    }

    #[test]
    fn stale_positions_are_mapped_through_the_journal() {
        let mut ed = Editor::from_markdown("One\n\nTwo\n");
        let two = Position { block: ed.doc.blocks[1].id, offset: 2 };
        let anchor = ed.anchor_at(Position { block: ed.doc.blocks[0].id, offset: 3 });
        caret_at(&mut ed, 0, 0);
        ed.insert_text(">> ", t0());
        caret_at(&mut ed, 1, 0);
        ed.delete_backward(t0());
        assert_eq!(ed.doc.blocks[0].text(), ">> OneTwo");
        assert_eq!(ed.resolve(two), Position { block: ed.doc.blocks[0].id, offset: ">> OneTw".len() });
        assert_eq!(ed.resolve_anchor(anchor), Position { block: ed.doc.blocks[0].id, offset: ">> One".len() });
    }

    #[test]
    fn cancelled_composition_leaves_no_undo_step() {
        let mut ed = Editor::from_markdown("Hello\n");
        caret_at(&mut ed, 0, 5);
        ed.begin_composition();
        ed.insert_text_with("k", EditIntent::Composition, t0());
        let id = ed.doc.blocks[0].id;
        ed.set_selection(Selection { anchor: Position { block: id, offset: 5 }, head: Position { block: id, offset: 6 } });
        ed.insert_text_with("", EditIntent::Composition, t0());
        ed.end_composition();
        assert_eq!(ed.doc.blocks[0].text(), "Hello");
        assert!(!ed.history.can_undo());
        assert!(!ed.doc.blocks[0].dirty, "the block is clean again");
    }
}
