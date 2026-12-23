//! UI-agnostic rich-text document model (no gpui dependency).
//!
//! The document is a flat list of leaf blocks. Containers (block quotes, list items) are not
//! tree nodes: every leaf carries its container path, like a paragraph in Word carries its list
//! level. Every container has an identity (`ContainerId`), so two adjacent quotations stay two
//! quotations and a continuation paragraph knows which item it continues. `normalize` keeps the
//! paths expressible in Markdown after every structural edit (invariants I7-I9).

pub mod edit;
pub mod gaps;
pub mod inline;
pub mod markdown;
pub mod notes;
pub mod premises;
pub mod times;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

pub use edit::{Affinity, EditIntent, Editor, FindOptions, Position, Selection, Step, Transaction};
pub use inline::{Inline, Link, LinkKind, Marks, RefForm, Run, Style};
pub use times::{Video, VideoTime};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(pub u64);

/// Identity of one container (one block quote, one list item). `0` means "not assigned yet"
/// (fragments built by callers); the document gives such containers fresh ids on insert.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ContainerId(pub u32);

/// Leaf block kinds. Heading levels follow the document's `HeadingMap`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph,
    /// TitleFirst documents only: the one `#` heading, first after any leading Raw blocks.
    Title,
    /// 1..=6 in Plain documents (`#` = 1); 1..=5 in TitleFirst documents (`##` = 1).
    Heading(u8),
    Code { info: String },
    Rule,
    /// Unsupported Markdown kept verbatim. Its text is the source with container prefixes removed.
    Raw,
    /// The text of a footnote, with its label. One paragraph at the top level; any other is Raw.
    Note(Arc<str>),
    /// A paragraph with a number the text can refer to, with its label. At the top level only.
    Premise(Arc<str>),
}

impl BlockKind {
    pub fn is_textual(&self) -> bool {
        matches!(self, BlockKind::Paragraph | BlockKind::Title | BlockKind::Heading(_) | BlockKind::Note(_) | BlockKind::Premise(_))
    }
    pub fn is_note(&self) -> bool {
        matches!(self, BlockKind::Note(_))
    }
    /// Rule and Raw blocks are selected as a whole: their only caret position is offset 0 and no
    /// Text step ever targets them (I3).
    pub fn is_atomic(&self) -> bool {
        matches!(self, BlockKind::Rule | BlockKind::Raw)
    }
    pub fn is_code(&self) -> bool {
        matches!(self, BlockKind::Code { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    /// Marker byte: `-`, `*` or `+`.
    Bullet(u8),
    /// Delimiter byte: `.` or `)`.
    Ordered(u8),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    pub id: ContainerId,
    pub kind: ListKind,
    /// This leaf is the first leaf of the item (it carries the marker).
    pub first: bool,
    /// `Some` for task items (on the first leaf only).
    pub checked: Option<bool>,
    /// Source number for ordered items; display numbers are recomputed from the first item.
    pub number: u64,
    /// Tight lists have no blank line between items. Equal for every item of one list (`normalize`).
    pub tight: bool,
    /// Content indent of the item in the source, relative to its parent (0 = not from the source).
    /// Lets the writer keep a clean continuation leaf verbatim under a clean first leaf.
    pub pad: u8,
}

impl ListItem {
    pub fn new(kind: ListKind, checked: Option<bool>) -> ListItem {
        ListItem { id: ContainerId(0), kind, first: true, checked, number: 1, tight: true, pad: 0 }
    }
    /// The copy that a following leaf of the same item carries.
    pub fn continuation(&self) -> ListItem {
        ListItem { first: false, checked: None, ..self.clone() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Container {
    Quote { id: ContainerId },
    Item(ListItem),
}

impl Container {
    /// A quote container for a fragment; it gets a fresh id when inserted.
    pub fn quote() -> Container {
        Container::Quote { id: ContainerId(0) }
    }
    pub fn id(&self) -> ContainerId {
        match self {
            Container::Quote { id } => *id,
            Container::Item(i) => i.id,
        }
    }
    pub fn set_id(&mut self, new: ContainerId) {
        match self {
            Container::Quote { id } => *id = new,
            Container::Item(i) => i.id = new,
        }
    }
    /// Same container instance (same variant, same id).
    pub fn same(&self, o: &Container) -> bool {
        match (self, o) {
            (Container::Quote { id: a }, Container::Quote { id: b }) => a == b,
            (Container::Item(a), Container::Item(b)) => a.id == b.id,
            _ => false,
        }
    }
    /// The copy a following leaf of the same container carries.
    pub fn continued(&self) -> Container {
        match self {
            Container::Quote { id } => Container::Quote { id: *id },
            Container::Item(i) => Container::Item(i.continuation()),
        }
    }
    pub fn is_quote(&self) -> bool {
        matches!(self, Container::Quote { .. })
    }
}

/// The container prefix a block inserted after a leaf with `path` continues (items become
/// continuation copies).
pub fn continuation_path(path: &[Container]) -> Vec<Container> {
    path.iter().map(Container::continued).collect()
}

/// Number of leading containers `b` continues from `a` (same instances; items not restarted).
pub fn common_prefix(a: &[Container], b: &[Container]) -> usize {
    let mut k = 0;
    while k < a.len() && k < b.len() {
        let cont = match (&a[k], &b[k]) {
            (Container::Quote { id: x }, Container::Quote { id: y }) => x == y,
            (Container::Item(x), Container::Item(y)) => x.id == y.id && !y.first,
            _ => false,
        };
        if !cont {
            break;
        }
        k += 1;
    }
    k
}

/// Where a parsed block came from. `ord` is its position in the parse, so two clean blocks are
/// "originally adjacent" when their ords differ by one, and the source between them is reused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceSpan {
    pub range: Range<usize>,
    pub ord: u32,
}

#[derive(Clone, Debug)]
pub struct Block {
    pub id: BlockId,
    pub kind: BlockKind,
    pub path: Vec<Container>,
    pub inline: Inline,
    /// The moments of a video it was written at (`times.rs`): only beside a paragraph or a premise that has words.
    pub times: Vec<VideoTime>,
    pub src: Option<SourceSpan>,
    pub dirty: bool,
    /// Globally unique per content state; the layout cache keys on (id, rev).
    pub rev: u64,
}

impl Block {
    pub fn is_clean(&self) -> bool {
        !self.dirty && self.src.is_some()
    }
    pub fn text(&self) -> &str {
        &self.inline.text
    }
    pub fn list_item(&self) -> Option<&ListItem> {
        match self.path.last() {
            Some(Container::Item(item)) => Some(item),
            _ => None,
        }
    }
    pub fn quote_depth(&self) -> usize {
        self.path.iter().filter(|c| c.is_quote()).count()
    }
    pub fn list_depth(&self) -> usize {
        self.path.iter().filter(|c| matches!(c, Container::Item(_))).count()
    }
    /// Content equality ignoring identity, source and formatting-only list facts (ids, number,
    /// tight, pad). Container identity is compared document-wide by `markdown::skeleton`.
    pub fn same_content(&self, other: &Block) -> bool {
        fn norm(p: &[Container]) -> Vec<Container> {
            p.iter()
                .map(|c| match c {
                    Container::Item(i) => Container::Item(ListItem {
                        id: ContainerId(0),
                        number: 0,
                        tight: true,
                        pad: 0,
                        ..i.clone()
                    }),
                    Container::Quote { .. } => Container::quote(),
                })
                .collect()
        }
        self.kind == other.kind
            && self.times == other.times
            && norm(&self.path) == norm(&other.path)
            && markdown::flat(&self.inline) == markdown::flat(&other.inline)
    }
}

#[derive(Clone, Debug)]
pub struct OutlineItem {
    pub block: BlockId,
    /// 0 = Title, 1.. = heading level.
    pub level: u8,
    pub text: String,
}

/// How Markdown heading levels map to paragraph styles. Persisted per essay by the app (the
/// essays row); detected only on the first open of a foreign file (§3.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HeadingMap {
    /// `#` = Title (once, first), `##`..`####` = Heading 1..3.
    #[default]
    TitleFirst,
    /// `#`..`###` = Heading 1..3; no Title.
    Plain,
}

/// Line endings of the file. Crlf files are parsed as LF and written back with CRLF everywhere.
/// Mixed files are parsed as they are (edited blocks are written with LF).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Eol {
    #[default]
    Lf,
    Crlf,
    Mixed,
}

#[derive(Clone, Debug)]
pub struct Document {
    pub blocks: Vec<Block>,
    /// The (BOM-stripped, CRLF-normalized) text the document was parsed from; clean blocks and
    /// the gaps between originally adjacent clean blocks are copied from it on save.
    pub source: Arc<str>,
    pub heading_map: HeadingMap,
    pub eol: Eol,
    pub bom: bool,
    /// `ord` of the last block of the parse: only that block, if still verbatim and still last,
    /// carries the source's trailing text (final newline, trailing blank lines) on save.
    pub last_ord: Option<u32>,
    next_id: u64,
    next_rev: u64,
    next_cid: u32,
}

impl Default for Document {
    fn default() -> Self {
        let mut d = Document {
            blocks: Vec::new(),
            source: Arc::from(""),
            heading_map: HeadingMap::TitleFirst,
            eol: Eol::Lf,
            bom: false,
            last_ord: None,
            next_id: 1,
            next_rev: 1,
            next_cid: 1,
        };
        let b = d.new_block(BlockKind::Paragraph, Vec::new(), Inline::default());
        d.blocks.push(b);
        d
    }
}

impl Document {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn from_parts(
        blocks: Vec<Block>,
        source: Arc<str>,
        next_id: u64,
        next_rev: u64,
        next_cid: u32,
        heading_map: HeadingMap,
        eol: Eol,
        bom: bool,
    ) -> Self {
        let last_ord = blocks.iter().filter_map(|b| b.src.as_ref().map(|s| s.ord)).max();
        let mut d = Document { blocks, source, heading_map, eol, bom, last_ord, next_id, next_rev, next_cid };
        if d.blocks.is_empty() {
            let b = d.new_block(BlockKind::Paragraph, Vec::new(), Inline::default());
            d.blocks.push(b);
        }
        d
    }

    pub fn fresh_id(&mut self) -> BlockId {
        let id = BlockId(self.next_id);
        self.next_id += 1;
        id
    }

    pub fn fresh_rev(&mut self) -> u64 {
        let r = self.next_rev;
        self.next_rev += 1;
        r
    }

    pub fn fresh_cid(&mut self) -> ContainerId {
        let c = ContainerId(self.next_cid);
        self.next_cid += 1;
        c
    }

    /// Gives every unassigned container (id 0) of `path` a fresh id.
    pub fn assign_ids(&mut self, path: &mut [Container]) {
        for c in path {
            if c.id() == ContainerId(0) {
                let id = self.fresh_cid();
                c.set_id(id);
            }
        }
    }

    /// A new dirty block (no source). Unassigned containers get fresh ids. The links to a video that `inline` begins with
    /// become the times of the block, as when a file is read.
    pub fn new_block(&mut self, kind: BlockKind, mut path: Vec<Container>, mut inline: Inline) -> Block {
        self.assign_ids(&mut path);
        let times = if kind.takes_times() { times::lift(&mut inline) } else { Vec::new() };
        Block { id: self.fresh_id(), kind, path, inline, times, src: None, dirty: true, rev: self.fresh_rev() }
    }

    /// An empty paragraph under each heading that has nothing below it, to write in. They are there only while the text
    /// is edited: a save leaves out the ones nobody wrote in. Returns the first of them.
    pub fn make_room_under_headings(&mut self) -> Option<BlockId> {
        let level = |b: &Block| match b.kind {
            BlockKind::Heading(level) if b.path.is_empty() => Some(level),
            _ => None,
        };
        let mut first = None;
        let mut ix = 0;
        while ix < self.blocks.len() {
            if let Some(here) = level(&self.blocks[ix])
                && self.blocks.get(ix + 1).is_none_or(|next| level(next).is_some_and(|next| next <= here))
            {
                let room = self.new_block(BlockKind::Paragraph, Vec::new(), Inline::default());
                first = first.or(Some(room.id));
                self.blocks.insert(ix + 1, room);
            }
            ix += 1;
        }
        first
    }

    /// Looks through the blocks one after another.
    pub fn index_of(&self, id: BlockId) -> Option<usize> {
        self.blocks.iter().position(|b| b.id == id)
    }

    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.blocks.iter().find(|b| b.id == id)
    }

    pub fn plain_text(&self) -> String {
        let mut s = String::new();
        for (i, b) in self.blocks.iter().enumerate() {
            if i > 0 {
                s.push('\n');
            }
            s.push_str(&b.inline.text.replace(inline::ATOM_CHAR, ""));
        }
        s
    }

    pub fn word_count(&self) -> usize {
        use unicode_segmentation::UnicodeSegmentation as _;
        self.blocks
            .iter()
            .filter(|b| !matches!(b.kind, BlockKind::Raw | BlockKind::Code { .. }))
            .map(|b| gaps::without(&b.inline.text).unicode_words().count())
            .sum()
    }

    pub fn outline(&self) -> Vec<OutlineItem> {
        self.blocks
            .iter()
            .filter_map(|b| {
                let level = match b.kind {
                    BlockKind::Title => 0,
                    BlockKind::Heading(n) => n,
                    _ => return None,
                };
                Some(OutlineItem { block: b.id, level, text: b.inline.text.clone() })
            })
            .collect()
    }

    /// Display number for an ordered list item's first leaf at `ix` (None for other blocks):
    /// the first item's number plus the count of earlier sibling items in the same list.
    pub fn display_number(&self, ix: usize) -> Option<u64> {
        let b = &self.blocks[ix];
        let item = b.list_item()?;
        if !item.first || !matches!(item.kind, ListKind::Ordered(_)) {
            return None;
        }
        let d = b.path.len() - 1;
        let (mut start, mut count) = (item.number, 0u64);
        for j in (0..ix).rev() {
            let p = &self.blocks[j];
            if p.path.len() <= d || !same_instances(&p.path[..d], &b.path[..d]) {
                break;
            }
            match &p.path[d] {
                Container::Item(pi) if pi.kind == item.kind => {
                    if pi.first {
                        count += 1;
                        start = pi.number;
                    }
                }
                _ => break,
            }
        }
        Some(start + count)
    }

    /// Index of the first block of the text itself (where a Title may live).
    pub fn title_slot(&self) -> usize {
        self.blocks.iter().position(|b| b.kind != BlockKind::Raw && !b.kind.is_note()).unwrap_or(0)
    }

    /// Structural repairs that make every path expressible in Markdown, for the top-level runs
    /// that intersect `touched` (block indices). Returns `(index, repaired block)` pairs; the
    /// editor applies them as ordinary steps so undo stays exact.
    ///
    /// - orphan item continuations (I7) are dropped (the leaf moves out one level);
    /// - a container id reused after its run ended gets a fresh id (two quotes stay two quotes);
    /// - continuation copies of an item equal its first leaf's copy (I8);
    /// - task items keep `checked` only on a Paragraph that is directly in the item (I9);
    /// - Title only in the title slot, top level, TitleFirst (I5); no hard breaks in headings (I4);
    /// - one tightness per list, loose when a direct child cannot follow without a blank line.
    pub fn normalize(&mut self, touched: Range<usize>) -> Vec<(usize, Block)> {
        self.normalize_with(touched, true)
    }

    fn normalize_with(&mut self, touched: Range<usize>, tightness: bool) -> Vec<(usize, Block)> {
        let n = self.blocks.len();
        if n == 0 {
            return Vec::new();
        }
        let lo = touched.start.min(n - 1);
        let hi = touched.end.clamp(lo + 1, n);
        // Extend to whole top-level runs: a run starts after a block with an empty path.
        let mut s = lo;
        while s > 0 && !self.blocks[s - 1].path.is_empty() {
            s -= 1;
        }
        let mut e = hi;
        while e < n && !self.blocks[e].path.is_empty() {
            e += 1;
        }
        let title_slot = self.title_slot();
        let mut seen: HashSet<ContainerId> = HashSet::new();
        for b in &self.blocks[..s] {
            for c in &b.path {
                seen.insert(c.id());
            }
        }
        let mut remap: HashMap<ContainerId, ContainerId> = HashMap::new();
        let mut prev: Vec<Container> = Vec::new();
        let mut paths: Vec<(Vec<Container>, BlockKind, Inline)> = Vec::with_capacity(e - s);
        for i in s..e {
            let (bpath, mut kind, mut inline) =
                (self.blocks[i].path.clone(), self.blocks[i].kind.clone(), self.blocks[i].inline.clone());
            let mut out: Vec<Container> = Vec::with_capacity(bpath.len());
            let mut continuing = true;
            for c in &bpath {
                let d = out.len();
                let x = c.id();
                let mapped = remap.get(&x).copied().unwrap_or(x);
                let cont = continuing
                    && prev.get(d).is_some_and(|p| {
                        p.id() == mapped
                            && match (p, c) {
                                (Container::Quote { .. }, Container::Quote { .. }) => true,
                                (Container::Item(_), Container::Item(ci)) => !ci.first,
                                _ => false,
                            }
                    });
                if cont {
                    out.push(prev[d].continued());
                    continue;
                }
                continuing = false;
                if matches!(c, Container::Item(ci) if !ci.first) {
                    continue; // orphan continuation (I7): drop the container, the leaf moves out
                }
                let mut c2 = c.clone();
                if seen.contains(&x) || x == ContainerId(0) {
                    let nid = self.fresh_cid();
                    remap.insert(x, nid);
                    c2.set_id(nid);
                } else {
                    remap.remove(&x);
                }
                seen.insert(c2.id());
                out.push(c2);
            }
            if kind.is_note() {
                out.clear();
            }
            if kind.is_premise() && !out.is_empty() {
                kind = BlockKind::Paragraph;
            }
            // I9: `checked` only on a Paragraph directly inside its item.
            let last = out.len().saturating_sub(1);
            for (d, c) in out.iter_mut().enumerate() {
                if let Container::Item(it) = c
                    && it.checked.is_some()
                    && (!it.first || d != last || kind != BlockKind::Paragraph)
                {
                    it.checked = None;
                }
            }
            // I5 / I4.
            if kind == BlockKind::Title
                && (i != title_slot || !out.is_empty() || self.heading_map == HeadingMap::Plain)
            {
                kind = BlockKind::Heading(1);
            }
            if matches!(kind, BlockKind::Title | BlockKind::Heading(_)) && inline.text.contains('\n') {
                inline.text = inline.text.replace('\n', " ");
            }
            prev = out.clone();
            paths.push((out, kind, inline));
        }
        // Which leaves will be written verbatim (approximately: clean and structurally unchanged);
        // the source gap between two such leaves that were adjacent is copied by the writer.
        let untight = |p: &[Container]| -> Vec<Container> {
            p.iter()
                .map(|c| match c {
                    Container::Item(i) => Container::Item(ListItem { tight: true, ..i.clone() }),
                    q => q.clone(),
                })
                .collect()
        };
        let structural: Vec<bool> = paths
            .iter()
            .enumerate()
            .map(|(k, (path, kind, inline))| {
                let b = &self.blocks[s + k];
                untight(&b.path) != untight(path) || b.kind != *kind || b.inline != *inline
            })
            .collect();
        if tightness {
            let views: Vec<LeafView> = paths
                .iter()
                .enumerate()
                .map(|(k, (path, kind, inline))| {
                    let b = &self.blocks[s + k];
                    let src = if b.is_clean() && !structural[k] { b.src.as_ref() } else { None };
                    LeafView { path, kind, inline, src }
                })
                .collect();
            for (d, blocks, tight) in list_tightness(&views, &self.source) {
                for j in blocks {
                    if let Container::Item(it) = &mut paths[j].0[d] {
                        it.tight = tight;
                    }
                }
            }
        }
        let mut changed = Vec::new();
        for (k, (path, kind, inline)) in paths.into_iter().enumerate() {
            let i = s + k;
            let b = &self.blocks[i];
            if b.path != path || b.kind != kind || b.inline != inline {
                // A tightness-only change re-lays out the block but does not rewrite it.
                let mut nb = b.clone();
                nb.path = path;
                nb.kind = kind;
                nb.inline = inline;
                nb.dirty = b.dirty || structural[k];
                nb.rev = self.fresh_rev();
                changed.push((i, nb));
            }
        }
        changed
    }

    /// Invariants I1-I9 (tests and debug builds).
    pub fn debug_check(&self) {
        assert!(!self.blocks.is_empty(), "I1: a document has at least one block");
        let mut ids = HashSet::new();
        for (i, b) in self.blocks.iter().enumerate() {
            assert!(ids.insert(b.id), "I6: block ids are unique");
            b.inline.debug_check();
            for c in &b.path {
                assert_ne!(c.id(), ContainerId(0), "containers have ids");
            }
            match b.kind {
                BlockKind::Rule => assert!(b.inline.is_empty(), "I3: a rule has no text"),
                BlockKind::Raw => assert!(
                    b.inline.runs.iter().all(|r| r.style == Style::plain()),
                    "I3: Raw text is plain source"
                ),
                BlockKind::Note(_) | BlockKind::Premise(_) => assert!(b.path.is_empty(), "in no list and no quote"),
                BlockKind::Title | BlockKind::Heading(_) => {
                    assert!(!b.inline.text.contains('\n'), "I4: no hard breaks in headings")
                }
                _ => {}
            }
            assert!(b.times.is_empty() || b.kind.takes_times() && b.has_words(), "times stand beside words");
            assert!(!b.kind.takes_times() || times::opening(&b.inline).is_none(), "a paragraph begins with its words");
            if b.kind == BlockKind::Title {
                assert!(
                    i == self.title_slot() && b.path.is_empty() && self.heading_map == HeadingMap::TitleFirst,
                    "I5: Title only in the title slot of a TitleFirst document"
                );
            }
        }
        // I7-I9: the document is a fixpoint of the structural part of `normalize`.
        let mut probe = self.clone();
        let changed: Vec<usize> = probe.normalize_with(0..self.blocks.len(), false).into_iter().map(|c| c.0).collect();
        assert!(changed.is_empty(), "I7-I9: paths are not normalized at blocks {changed:?}");
    }
}

/// Same container instances (ids and variants) at every depth.
pub fn same_instances(a: &[Container], b: &[Container]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same(y))
}

/// What the tightness rule needs to know about one leaf. `src` is set only for leaves the writer
/// will copy verbatim (clean, structurally unchanged).
pub struct LeafView<'a> {
    pub path: &'a [Container],
    pub kind: &'a BlockKind,
    pub inline: &'a Inline,
    pub src: Option<&'a SourceSpan>,
}

/// One tightness per list, as the saved file will read it: a blank line in a copied source gap,
/// or one the writer must emit (`can_follow_tight`), makes the list loose; a rewritten gap
/// follows the list's current tightness (looseness is kept, never invented). Returns
/// (depth, leaves, tight) per list. Used by `normalize` and by the writer's `persisted`.
pub fn list_tightness(leaves: &[LeafView], source: &str) -> Vec<(usize, Vec<usize>, bool)> {
    let paths: Vec<&[Container]> = leaves.iter().map(|l| l.path).collect();
    let mut out = Vec::new();
    for run in list_runs(&paths) {
        let d = run.depth;
        let current = run.blocks.iter().find_map(|&j| match &paths[j][d] {
            Container::Item(it) if it.first => Some(it.tight),
            _ => None,
        });
        let (mut needs_loose, mut src_blank, mut rewritten) = (false, false, false);
        for w in run.blocks.windows(2) {
            let (a, b) = (w[0], w[1]);
            if b != a + 1 {
                continue;
            }
            let (la, lb) = (&leaves[a], &leaves[b]);
            let Some(gap) = list_gap(la.path, lb.path, d) else { continue };
            match (la.src, lb.src) {
                (Some(x), Some(y)) if y.ord == x.ord + 1 => {
                    src_blank |= source.get(x.range.end..y.range.start).unwrap_or("").matches('\n').count() >= 2;
                }
                _ => {
                    rewritten = true;
                    if gap == ListGap::Child && !can_follow_tight(la.path, la.kind, lb.path, lb.kind, lb.inline, d + 1) {
                        needs_loose = true;
                    }
                }
            }
        }
        let tight = !needs_loose && !src_blank && (!rewritten || current.unwrap_or(true));
        out.push((d, run.blocks, tight));
    }
    out
}

/// A gap between two consecutive leaves that decides whether the list at depth `d` is loose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListGap {
    /// Between two sibling items of the list.
    Item,
    /// Between two direct children of one item (not inside a nested list).
    Child,
}

pub fn list_gap(pa: &[Container], pb: &[Container], d: usize) -> Option<ListGap> {
    let cp = common_prefix(pa, pb);
    if cp == d && matches!(pb.get(d), Some(Container::Item(y)) if y.first) {
        return Some(ListGap::Item);
    }
    let nested_siblings = matches!((pa.get(d + 1), pb.get(d + 1)),
        (Some(Container::Item(x)), Some(Container::Item(y))) if y.first && x.kind == y.kind);
    (cp == d + 1 && !nested_siblings).then_some(ListGap::Child)
}

pub struct ListRun {
    pub depth: usize,
    /// Indices (into the slice given to `list_runs`) of every leaf inside the run's items.
    pub blocks: Vec<usize>,
}

/// Maximal runs of sibling items (same parent, same marker kind) at each depth.
pub fn list_runs(paths: &[&[Container]]) -> Vec<ListRun> {
    let mut done = Vec::new();
    // open[d] = (parent prefix, kind, run)
    let mut open: Vec<Option<(Vec<Container>, ListKind, ListRun)>> = Vec::new();
    for (j, p) in paths.iter().enumerate() {
        // Close runs that this leaf does not continue.
        for d in 0..open.len() {
            let keep = match (&open[d], p.get(d)) {
                (Some((parent, kind, _)), Some(Container::Item(it))) => {
                    same_instances(parent, &p[..d]) && it.kind == *kind
                }
                _ => false,
            };
            if !keep && let Some((_, _, run)) = open[d].take() {
                done.push(run);
            }
        }
        for d in 0..p.len() {
            if let Container::Item(it) = &p[d] {
                if open.len() <= d {
                    open.resize_with(d + 1, || None);
                }
                match &mut open[d] {
                    Some((_, _, run)) => run.blocks.push(j),
                    None => open[d] = Some((p[..d].to_vec(), it.kind, ListRun { depth: d, blocks: vec![j] })),
                }
            }
        }
    }
    for (_, _, run) in open.into_iter().flatten() {
        done.push(run);
    }
    done
}

/// Whether, inside a tight list item, leaf `b` (starting a direct child of the item at depth
/// `k - 1`) can follow leaf `a` with only a newline between them. Shared by `normalize` (which
/// makes the list loose otherwise) and the writer (which then writes a blank line).
pub fn can_follow_tight(pa: &[Container], ka: &BlockKind, pb: &[Container], kb: &BlockKind, b_inline: &Inline, k: usize) -> bool {
    let a_direct = pa.len() == k;
    let a_para = *ka == BlockKind::Paragraph;
    match pb.get(k) {
        Some(Container::Item(y)) if y.first => {
            // A list may interrupt a paragraph if it is a bullet list or starts at 1, and its
            // first item is not empty (an empty `-` under a paragraph is a setext underline).
            let ok_start = matches!(y.kind, ListKind::Bullet(_)) || y.number == 1;
            let nonempty = pb.len() > k + 1 || !b_inline.is_blank();
            !a_para || (ok_start && nonempty)
        }
        // A quote may interrupt a paragraph, but directly after another quote it would join it.
        Some(Container::Quote { .. }) => !matches!(pa.get(k), Some(Container::Quote { .. })),
        Some(_) => false,
        None if !a_direct => {
            // After a nested list or quote: a paragraph line would be a lazy continuation; a
            // heading, fence or thematic break line cannot be.
            matches!(kb, BlockKind::Title | BlockKind::Heading(_) | BlockKind::Code { .. } | BlockKind::Rule)
        }
        None => match (ka, kb) {
            (BlockKind::Raw, _) | (_, BlockKind::Raw) => false,
            (BlockKind::Paragraph, BlockKind::Paragraph | BlockKind::Rule) => false,
            _ => true,
        },
    }
}
