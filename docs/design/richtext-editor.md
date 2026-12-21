# Rich-text essay editor: architecture

> **Built (2026-12-21).** Where this and the code disagree, the code is right. `cb-ui-editor`, `cb-ui-book`, `cb-ui-dialogue` and
> `cb-ui-settings` never existed: their screens are in `ui/cb-ui-screens`. The shortcuts that exist are in `docs/PROJECT.md` §8.
> Kept for the reasons.

Status: revision 2. It was revised after two adversarial reviews (correctness, and performance with gpui), and it
is backed by a compiled probe (§18). Every high and medium finding is resolved or rejected with a reason in the
final section, "Review resolutions". Owner: the editor units of §17.

This document applies to the Write section of the Studio design ("WYSIWYG editor + toolbar, paragraph styles"). It
replaces the source-code-editor approach of DESIGN.md §9.3 for essays (EditorState with Markdown highlighting and a
uniform line height). Short inputs keep gpui-component inputs: the CaptureBar, the composer and titles.

Contents: 0 Decisions · 1 Goals · 2 Crates · 3 Document model · 4 Positions and selection · 5 Transactions and undo ·
6 Markdown codec · 7 Rendering · 8 Interaction (hit-testing, caret, IME, clipboard, find) · 9 Decorations ·
10 Toolbar command API · 11 Keymap · 12 Integration with Common Book · 13 Performance · 14 Accessibility ·
15 Public signatures · 16 Test plan · 17 Work breakdown · 18 Probe results · 19 Risks · Appendix A Alternatives ·
Review resolutions.

---

## 0. Decisions

| # | Decision | Why |
|---|---|---|
| D1 | We write our own editor on gpui 0.3 text primitives (`shape_text`, `WrappedLine`, `EntityInputHandler`). We do not use gpui-component's `EditorState`. | A word processor needs each paragraph style at its own size: Title, Heading 1-3 and Normal. `EditorState` is a code editor with one line height (DESIGN.md §9.4). The probe shows the primitives are enough (§18). |
| D2 | There are two crates. **`cb-richtext`** is pure: model, Markdown codec, edits, undo, find, counts. It has no gpui. **`cb-ui-richtext`** is the gpui view: layout, paint, input, keymap. | The model and codec are tested without a window, and the DAG rule "core never depends on gpui" holds. |
| D3 | The document is a flat list of leaf blocks. Each block carries a container path (`Quote { id }`, `Item(ListItem { id, .. })`), like Word list levels. **Every container has an identity**, so two adjacent quotations stay two quotations. `normalize` repairs paths after every structural edit, so every path can be expressed in Markdown (I7-I9). | Positions, rendering, virtualization and undo all work on one flat list. Identities and `normalize` give the flat list the same expressive power as the Markdown tree, without a tree to walk. |
| D4 | Heading mapping is per document. A *TitleFirst* document uses `#` = Title and `##`..`####` = Heading 1..3. A *Plain* document uses `#`..`###` = Heading 1..3. The mapping is **detected only on the first open of a file and then persisted per essay** (§3.1, §12.5). | Our own essays get a real Title. A foreign Markdown file with several `#` sections does not turn into a stack of Titles. Persistence means an edit can never flip the mapping on reopen. |
| D5 | The `.md` file stays the source of truth. Save copies untouched blocks byte-for-byte from the original source and rewrites only edited blocks. Edited text is written with **minimal, verified escaping**: a character is escaped only where it could start a construct. | User files never churn, and the diffs, sync and backups that people rely on stay clean. `snake_case`, `AT&T`, `5 < 6` and `[@key]` stay readable. |
| D6 | Underline is written as `<u>..</u>`. Bold, italic and strike use `**`, `*` and `~~`. Every rewritten block is parsed again with the document's link definitions, and the writer uses the first of four tiers that reproduces the block (§6.4). The last tiers use `<strong>`, `<em>` and `<del>`. | Markdown has no underline. HTML tags are standard CommonMark inline HTML. The check makes formatting loss impossible rather than unlikely. |
| D7 | Unsupported constructs are kept verbatim. Block-level ones become **atomic** `Raw` blocks: HTML, tables (until P1), footnote definitions, front matter and link definitions. Inline ones become atoms: images, footnote references, **Pandoc citations** (`[@key]`, `[see @a, p. 3; -@b]`) and inline HTML other than the mark tags. Math and definition-list syntax are not parser features, so they stay literal text. | Opening and saving a file never loses content. The app's own citation syntax is never escaped or split. |
| D8 | There are no per-run font sizes or colours. "Text size" in the toolbar means two things: paragraph styles, and document zoom (Ctrl+=/-/0). | Markdown cannot store font sizes. Allowing them would mean `<span style>` soup in the user's files. |
| D9 | The keymap is Word-like. Ctrl+B/I/U format. Ctrl+Alt+1..3 set headings and Ctrl+Alt+0 sets Normal. Ctrl+Shift+7/8 make lists. Tab and Shift+Tab indent and outdent list items. Enter splits and Backspace merges. This replaces the Essay rows of DESIGN.md §9.5 (§11). | Writers expect Word's chords. Ctrl+0 already means zoom reset. |
| D10 | IME and the platform text APIs see one leaf block at a time, addressed in UTF-16 within that block. A composition is **anchored to its block** (`marked: (BlockId, byte range)`). Any selection change that does not come from the input handler commits it first. | Windows IMM32 passes `None` ranges anyway, so a composition never spans blocks. Anchoring keeps a click mid-composition from editing the wrong block (§8.4). |
| D11 | The toolbar is app UI in `cb-ui-editor`, built on `gpui_kit::component`. It drives the view only through `RichTextView::run(Command)` and `active_state()`. A capture-phase `prevent_default` wrapper keeps focus in the editor (§10). | The view stays reusable and testable. The toolbar is a thin, testable mapping. |
| D12 | Autosave serializes a snapshot on the background executor. Blocks are `Arc`-shared, so the snapshot is a pointer copy. The saved text is parsed again and compared structurally before it is written (G6). | Clean serialize of 50k words takes 0.1 ms. Serialize after edits takes about 0.27 ms. The check parses in 1.5 ms (release, §13). |
| D13 | **Hard lines over 2 KB are shaped in fixed segments** of about 1.2 KB of text (`layout_line`). We wrap them ourselves with a port of gpui's own wrap rule, and paint row by row (§7.2). A keystroke re-shapes one segment, plus any visible rows whose text changed, however far the re-wrap cascades. | Shaping cost per keystroke must not grow with paragraph length. A 5,000-word paragraph measured 8.6 ms per keystroke with whole-paragraph shaping. With D13 it measures 0.8 ms, and a 10,000-word paragraph 1.1 ms (max 1.9 ms, §13). |
| D14 | Rule and Raw blocks are **atomic**. Their only caret position is offset 0 (the block is drawn selected). No Text step ever targets them. Backspace or Delete next to one selects it first, and a second press removes it, as Word does for a table. | Text can never merge into or out of verbatim source (D7). |

## 1. Goals and non-goals

Goals:
- A WYSIWYG editor that feels like a traditional word processor:
  - paragraph styles (Normal, Title, Heading 1-3, Quote, Code);
  - bold, italic, underline, strikethrough, inline code and links;
  - bulleted, numbered and check lists with nesting;
  - a divider; Book inserts; undo and redo;
  - find and replace, spell decorations, focus mode and critique frames.
- Markdown files stay readable and diff-friendly, and the app's own syntax (`[@key]`, `cb://entry/..` links)
  survives every edit.
- Budgets. The user's targets are hard limits; DESIGN.md §10's budgets are the CI guard. All of these hold at 50k
  words:
  - keystroke to frame at most 8 ms (user target), and 4 ms p99 for the CI guard;
  - the same for a single paragraph of up to 10,000 words;
  - smooth scrolling, meaning no frame over 8 ms while wheel-, page- or scrollbar-scrolling;
  - load at most 150 ms (user target);
  - resize rewrap at most 8 ms.

Non-goals (P0):
- collaborative editing;
- tables editable in place (P1 renders them, P2 edits them);
- images rendered inline (an atom chip with alt text in P0, a thumbnail in P1);
- per-run fonts, sizes or colours;
- comments stored in the file;
- HTML export changes (export reads the same Markdown);
- right-to-left paragraphs (bidi is resolved by DirectWrite per segment; §19).

## 2. Crates, files and DAG

```
crates/cb-richtext/              pure: no gpui, no tokio, no I/O
  Cargo.toml                     pulldown-cmark (workspace pin 0.13.6, default-features=false, features html+simd),
                                 unicode-segmentation 1.14; dev: proptest 1.12
  src/lib.rs                     re-exports (§15)
  src/model.rs                   BlockId, ContainerId, BlockKind, RawKind, Container, ListItem, ListKind, Block,
                                 Document, HeadingMap, Eol; normalize, list runs and tightness, debug_check
  src/inline.rs                  Marks, Link, LinkKind, RefForm, Style, Run, Inline (+ canonical form)
  src/position.rs                Position, Anchor, Affinity, Selection, DocRange, grapheme/word boundaries,
                                 UTF-16 maps, the position journal, resolve()
  src/step.rs                    Step (Text | Blocks with Seg map), apply/invert, MapEntry
  src/history.rs                 Transaction, EditIntent, History (grouping, barriers, composition groups)
  src/editor.rs                  Editor: selection + document + history; every command
  src/commands.rs                Command, ParagraphStyle, ListChoice, ActiveState
  src/markdown/{mod,parse,write,escape,cite,verify,fragment}.rs   codec (§6)
  src/find.rs, src/outline.rs, src/count.rs           find/replace engine, outline, word counts
ui/cb-ui-richtext/               gpui view (gpui-kit =1.0.0; icu_segmenter =2.4.0, the line breaker gpui 0.3 wraps with)
  src/lib.rs, src/view.rs        RichTextView entity, events, public API
  src/element.rs                 DocElement (request_layout / prepaint / paint)
  src/layout.rs, src/segment.rs  per-block shaping, fixed segments of long lines + gpui wrap-rule port, rows, hit-testing
  src/typography.rs, src/cache.rs, src/heights.rs   paragraph-style metrics, layout cache, height sum tree
  src/display.rs                 model <-> display text for atoms (labels, citation short forms)
  src/input.rs                   EntityInputHandler (IME), clipboard glue
  src/mouse.rs, src/scroll.rs    hit-testing, drag-select, right button, anchor scrolling, autoscroll, scrollbar handle
  src/decorations.rs             decoration layers and their painting
  src/actions.rs, src/keymap.rs  actions!(richtext, ..), keymap()
```

The DAG of DESIGN.md §3.2 gains two rows:

```
cb-richtext     -> (pulldown-cmark, unicode-segmentation)          core crate: never gpui, never tokio
cb-ui-richtext  -> cb-richtext, cb-ui-kit, cb-types, gpui-kit, icu_segmenter (already in the tree via gpui)
cb-ui-editor    -> ... + cb-richtext, cb-ui-richtext   (lsp-types is dropped: providers become our own popovers, §12.3)
```

The UI-crate rule changes to "UI crates may depend only on `cb-api`, `cb-types`, `cb-text`, `cb-spell`,
`cb-richtext`, `cb-ui-kit`, `cb-ui-richtext` and external UI crates". `cargo xtask check-dag` gets both names. The
`set_value` contract check in DESIGN.md §3.2 becomes a check on `.load_document(`, which clears undo: it may appear
in cb-ui-editor only in `essay/load.rs`.

## 3. Document model

### 3.1 Blocks

```rust
pub struct BlockId(pub u64);                        // stable for the block's life; never reused in a session
pub struct ContainerId(pub u32);                    // one block quote or one list item; 0 = "assign on insert"
pub enum BlockKind {
    Paragraph,
    Title,                                          // TitleFirst only; only in the title slot (I5)
    Heading(u8),                                    // 1..=6 (toolbar offers 1..=3; deeper levels render like Heading 3)
    Code { info: String },                          // fenced or indented code; text is the code
    Rule,                                           // divider; atomic, no text
    Raw(RawKind),                                   // verbatim source without container prefixes; atomic
}
pub enum RawKind { Html, Table, FootnoteDefinition, FrontMatter, Definitions, Other }   // rendering hint only
pub struct Block {
    pub id: BlockId,
    pub kind: BlockKind,
    pub path: Vec<Container>,                       // outermost first
    pub inline: Inline,                             // text + runs (§3.3)
    pub src: Option<SourceSpan>,                    // where the block came from in Document::source (+ parse ordinal)
    pub dirty: bool,                                // rewritten canonically on save
    pub rev: u64,                                   // globally unique per content state; the layout cache key
}
pub enum Container { Quote { id: ContainerId }, Item(ListItem) }
pub struct ListItem {
    pub id: ContainerId, pub kind: ListKind,
    pub first: bool,                                // this leaf opens the item (carries the marker)
    pub checked: Option<bool>,                      // task items, first leaf only (I9)
    pub number: u64,                                // source number; display numbers are computed (§3.2)
    pub tight: bool,                                // one value per list (normalize)
    pub pad: u8,                                    // content indent measured in the source (0 = not from source)
}
pub enum ListKind { Bullet(u8 /* - * + */), Ordered(u8 /* . ) */) }
pub enum HeadingMap { TitleFirst, Plain }
pub enum Eol { Lf, Crlf, Mixed }
pub struct Document {
    pub blocks: Vec<Arc<Block>>,                    // Arc::make_mut on edit; snapshots are pointer copies (D12)
    pub source: Arc<str>,                           // BOM-stripped, CRLF-normalized text the document was parsed from
    pub heading_map: HeadingMap, pub eol: Eol, pub bom: bool,
    /* last_ord, id/rev/container-id counters, id->index map rebuilt after Blocks steps */
}
```

Mapping of Markdown to the model:

| Markdown | TitleFirst | Plain |
|---|---|---|
| `# x` / setext `x\n===` | Title in the title slot (the first block after any leading Raw blocks such as front matter) | Heading(1) |
| `## x` / setext `---` | Heading(1) | Heading(2) |
| `### x` .. `###### x` | Heading(2) .. Heading(5) | Heading(3) .. Heading(6) |
| paragraph | Paragraph | Paragraph |
| `> ..` | `Container::Quote { id }` on every leaf inside; one id per `Start(BlockQuote)` | same |
| `-`/`*`/`+` item, `1.`/`1)` item, `- [ ]`/`- [x]` | `Container::Item` (id, marker, delimiter, number, `checked`, measured pad) | same |
| `---`, `***`, `___` | Rule | Rule |
| fenced / indented code | Code { info } (indented code is rewritten fenced only if edited) | same |
| HTML block, table, footnote def, front matter, link reference definitions, stray text between blocks | Raw(kind), verbatim | same |

**Heading map: detection and persistence.** On the first open of a file, the mapping is detected from the file
alone. The document is TitleFirst if there is no level-1 heading, or if the only one is top level and sits in the
title slot. Otherwise it is Plain. New documents are TitleFirst. The result is persisted with the essay
(`documents.heading_map`, §12.5) and passed to `parse_with` on every later open. If a persisted TitleFirst file
gains a second `#` heading through another editor, it is opened Plain, because it can no longer be TitleFirst.
In Plain documents the style menu hides Title. A P1 command, "Use a title", converts a Plain document to TitleFirst
by demoting every heading one level, as one undo step.

Invariants, checked by `Document::debug_check` after every transaction in tests and debug builds:
- **I1:** a document always has at least one block.
- **I2:** every `Item` that is not the last container of a path has `first == false`. A continuation leaf of an item
  repeats the item container with `first = false`.
- **I3:** Rule and Raw blocks are atomic. A Rule has no text. A Raw block's text is its source with container
  prefixes removed, and its runs are plain. No Text step targets either kind.
- **I4:** Title and Heading blocks contain no hard breaks. '\n' appears only in Paragraph, Code and Raw.
- **I5:** Title appears only in the title slot of a TitleFirst document, and at top level.
- **I6:** `rev` is globally unique per content state. Block ids are unique, and every container has an id.
- **I7:** every continuation container (`first == false`) continues a container that the preceding leaf has, with
  the same id at the same depth. Container ids are never reused after their run ends.
- **I8:** all copies of one item container are identical across its leaves, except for `first` and `checked`.
- **I9:** `checked` appears only on an item's first leaf, when that leaf is a Paragraph directly inside the item.

I7-I9 are checked as "the document is a fixpoint of `normalize`".

**`normalize(range)`** runs after every transaction that contains a Blocks step. It works over the top-level runs
that intersect the edit. It does the following:
- It drops orphan continuations (I7), so the leaf moves out one level, as Markdown would read it.
- It gives a reused container id a fresh one, so two quotes stay two quotes.
- It rewrites ancestor copies from the leaf that opened the item (I8).
- It clears `checked` where I9 forbids it.
- It demotes a misplaced Title to Heading 1 (I5) and replaces hard breaks in headings (I4).
- It recomputes one tightness per list (§3.2).

Its repairs are returned as ordinary Blocks steps of the same transaction, so undo stays exact.

Why flat leaves and not a tree: a caret position is (block, offset) in a single list. Rendering and virtualization
iterate one list, and undo snapshots whole leaves. Nesting changes (Tab, Shift+Tab, list toggles) edit `path`
only. The Markdown writer rebuilds the container structure from paths and ids (§6.3).

### 3.2 Lists, quotes and numbering

- **Display numbers** are computed, not stored. `Document::display_number(ix)` is the first item's number plus the
  count of earlier sibling items in the same list run. The real crate caches it per list run, invalidated by Blocks
  steps. `ListItem::number` keeps the source number, so clean blocks round-trip. The writer numbers items in display
  order from the first item's number. A new or toggled list starts at 1.
- **Tightness** is one value per list. Looseness that is copied from the source is kept and never invented. A list
  becomes loose only when a direct child cannot follow its predecessor without a blank line
  (`can_follow_tight`; for example, a paragraph after a nested list would be a lazy continuation). New lists are
  tight.
- **Checklists:** a checklist is a bullet list whose items have `checked: Some(_)`. Clicking the box (or
  Ctrl+Enter on the item, P1) toggles it as one transaction. Headings are disabled on task items, because
  `- [ ] ## x` is not a task in Markdown.
- **Item structure:**
  - Enter in an item's first leaf starts a sibling item that takes the rest of the item, including its nested
    children (Word).
  - Shift+Tab on a nested item makes it a sibling after its parent, and the parent's later children move into it,
    as Markdown would read the result.
- **Quotes:** each `Start(BlockQuote)` is one quote. A quotation inserted from the Book is always a new quote, even
  when it is inserted directly after or inside another quote. Enter out of a quote also starts fresh.

### 3.3 Inline content

```rust
pub struct Marks(pub u8);   // BOLD=1 ITALIC=2 UNDERLINE=4 STRIKE=8 CODE=16
pub enum RefForm { Full, Collapsed, Shortcut }
pub enum LinkKind { Inline, Autolink, Email /* url carries mailto: */, Reference { label: String, form: RefForm } }
pub struct Link { pub url: String, pub title: String, pub kind: LinkKind }
pub struct Style { pub marks: Marks, pub link: Option<Arc<Link>>, pub atom: Option<Arc<str>> }
pub struct Run { pub len: usize, pub style: Style }
pub struct Inline { pub text: String, pub runs: Vec<Run> }  // runs cover text exactly; adjacent equal runs merged
```

- **Text and breaks:** text is UTF-8. A hard line break is `'\n'`. A soft break is parsed as a space, and the text
  re-flows. A clean block keeps its original line breaks, because it is saved verbatim.
- **Atoms:** an atom is one `U+FFFC` character whose run carries `atom: Some(verbatim markdown)`. The caret treats
  it as one grapheme. Copy and save emit its source. It is painted from a display string (§7.2), never as U+FFFC.
  - An atom inside a link keeps the link (`[![badge](b.svg)](https://ci.example.com)`).
  - A multi-line atom stores its source without container prefixes, and the writer adds them back exactly once.
- **Citations:** Pandoc citation groups found in verbatim source text become atoms. The writer therefore never
  escapes their brackets, and `cb_text::md::cite_keys` reads them from the saved file unchanged. Text inserted by
  the app (`insert_inline_at`, Book inserts) is converted the same way. Citation text that the user types stays
  plain text, and it is written without escapes (§6.3). Content equality (`markdown::flat`) treats a citation atom
  and the same plain text as equal, so typing `[@key]` and reopening it as an atom is not a change.
- **Canonical form:** `Inline::canonical()` defines equality for round trips. It does the following:
  - removes bold, italic and strike from whitespace at the edges of a marked span (Markdown delimiters must touch
    text);
  - drops CODE from '\n';
  - drops spaces, tabs and hard breaks at the block's edges.

  Markdown strips edge spaces itself. The live model keeps them, so Enter followed by Backspace is exact within a
  session. The writer produces exactly this form.
- **Typing style:** at offset o, the typing style is the style of the character before o, with link and atom
  dropped. Word does not extend a hyperlink when you type after it. After a mark toggle with a collapsed selection,
  the "pending" style is used instead, which is Word's behaviour. Typing after the end of an inline-code span does
  not continue the code (a design rule; the probe still continues it).

## 4. Positions and selection

```rust
pub struct Position { pub block: BlockId, pub offset: usize }   // byte offset, grapheme boundary; 0 in Rule/Raw
pub struct Anchor { pub pos: Position, pub version: u64 }       // a position plus the journal version it was taken at
pub enum Affinity { Upstream, Downstream }                     // which side of a soft wrap the caret paints on
pub struct Selection { pub anchor: Position, pub head: Position }
pub struct DocRange { pub start: Position, pub end: Position }  // ordered
```

- **Ordering:** positions are ordered by (block index, offset). Lookups from id to index use a cached map that is
  rebuilt after Blocks steps only. Text steps never move blocks. The probe scans linearly, which is fine at 3,000
  blocks.
- **Movement:** left and right move by grapheme cluster (`unicode-segmentation`) and cross block boundaries. Word
  motion uses word-bound segments. Up and down are view operations (§8.2). Home and End go to the visual row edges.
- **Cross-block selections:** they cover the tail of the first block, every block in between, and the head of the
  last block. Deleting such a selection merges the first and last blocks. The merged block keeps the first block's
  kind and path. Two cases differ:
  - If the first block is atomic, it is removed, and the last block's tail survives with its own kind.
  - If exactly one of the two is Code, the text that joins the Code block is converted to its Markdown source, so
    marks, links and atoms are not silently lost.
- **`resolve(Position) -> Position`:** every position that comes from outside the editor goes through this one
  function at the API boundary. That covers `set_selection`, the `insert_*_at` calls, IME ranges, decorations and
  find results.
  - If the block is live, the offset is clamped to the length and snapped down to a char and grapheme boundary.
    In Rule and Raw blocks it becomes 0.
  - If the block was removed, the position is followed through the journal from the step that removed it.
  - Otherwise the caret is used.

  No external position can panic the editor.
- **Mapping:** every applied step is also recorded in a bounded **position journal** (8,192 entries; snapshots are
  not kept). The entries are:
  - a Text step maps offsets past the edit by its length delta;
  - a Blocks step carries an explicit map, `Vec<Seg { from, lo..=hi, to, at }>`. A split maps the tail's offsets
    into the new block. A merge maps the absorbed block's offsets to `at + (offset - lo)` in the surviving block. A
    block that keeps its id maps to itself.

  `resolve_anchor(Anchor)` maps an anchor through every later step. The app stores `Anchor`s for "the caret I
  left", which Book inserts target while focus is in the Margin. Decorations and find results are mapped the same
  way, so a misspelling or a critique frame in an absorbed or split paragraph keeps its characters.

## 5. Transactions and undo

```rust
pub struct Seg { pub from: BlockId, pub lo: usize, pub hi: usize, pub to: BlockId, pub at: usize }
pub enum Step {
    Text { block: BlockId, at: usize, removed: Inline, inserted: Inline, dirty: (bool, bool) },
    Blocks { index: usize, removed: Vec<Arc<Block>>, inserted: Vec<Arc<Block>>, map: Vec<Seg> },  // whole leaves
}
pub struct Transaction {
    pub steps: Vec<Step>, pub before: Selection, pub after: Selection,
    pub intent: EditIntent, pub time: Instant, pub group: Option<u64>,   // group = IME composition id
}
pub enum EditIntent { Typing, Backspace, DeleteForward, Composition, Other }
```

- **Invertible:** each step stores what it removed, so `step.inverted()` is exact. A Blocks step's map is inverted
  too. Undo applies the inverted steps in reverse order and restores `before`. Redo re-applies the steps and
  restores `after`. `Text` steps also restore the block's `dirty` flag, and `Blocks` steps restore whole snapshots,
  including `src` and `dirty`. Undoing back to the opened state therefore saves byte-identically (verified by 3,000
  random 40-command sequences, §18).
- **Normalization in the transaction:** repairs from `normalize` are steps of the same transaction, so one undo
  reverts both the edit and its repairs.
- **Grouping:** a transaction coalesces into the previous one when all five of these hold:
  - the intent is the same, and is Typing, Backspace, DeleteForward or Composition;
  - the composition group is the same (`None` for ordinary typing);
  - the previous `after` equals this transaction's `before`;
  - the gap is at most 600 ms, the same `undo_group_interval` as DESIGN.md §9.3;
  - no barrier was set.

  Barriers come from:
  - caret jumps (any `set_selection` that changes the selection);
  - mark toggles, **including a toggle with a collapsed selection** (the pending style);
  - structural commands;
  - focus loss;
  - programmatic inserts, both before and after;
  - the start and end of an IME composition.
- **IME:** `begin_composition()` opens a group id. Every Composition transaction carries it. `end_composition()`
  squashes the group's transactions into one transaction with intent Other, so it never coalesces with the next
  composition. A composition whose net effect is empty (cancelled with Esc) leaves no undo step and restores the
  block's `dirty` flag. Squashing works by group id, not by stack length, so it is correct at the 1,000-transaction
  limit.
- **Programmatic inserts:** `insert_blocks_at(at, blocks)` and `insert_inline_at(at, inline)` are one transaction
  each, with intent Other and barriers on both sides. They never need focus, and the view does not take focus.
  - `at` is resolved first (§4).
  - Inserting mid-paragraph splits the paragraph and trims spaces at the cut. Plain Enter does not trim, so that
    Enter followed by Backspace restores the text exactly.
  - Inserted blocks inherit the list items at the insertion point, so a quotation inserted in a list item becomes
    continuation content of that item. They never inherit quotes, so a quotation is always its own quote.
  - An insert at the Title, or at offset 0 of the Title, lands after the Title.
  - An insert at a Rule or Raw block lands in a new paragraph after it.
  - The caret goes to the end of the inserted content.
- **Limits:** the history keeps at most 1,000 transactions. P1 adds a memory cap: snapshots in Blocks steps are
  counted, and the oldest transactions are dropped beyond 32 MB.
- **History reset:** `load_document` is the only operation that clears history (contract check, §2).

## 6. Markdown codec

### 6.1 Parsing

**Preparation.** A UTF-8 BOM is stripped and recorded. A file whose line endings are all CRLF is normalized to LF
and recorded as `Eol::Crlf`, and the whole output is converted back on save. A file with mixed line endings is
parsed as it is (`Eol::Mixed`). Its edited blocks are written with LF, which is a documented normalization.

pulldown-cmark 0.13.6 is used with `into_offset_iter()` and these options:
- `ENABLE_TABLES`, `ENABLE_STRIKETHROUGH`, `ENABLE_TASKLISTS`, `ENABLE_FOOTNOTES`;
- `ENABLE_YAML_STYLE_METADATA_BLOCKS`, so that front matter becomes Raw instead of a rule plus a paragraph.

These options are deliberately **off**:
- smart punctuation, which changes text;
- heading attributes, which would strip `{#id}` from heading text;
- math and GFM alerts, which would turn literal text into constructs;
- definition lists, whose lines stay paragraphs.

The parser keeps a frame stack (Quote, List{loose, depth}, Item). It assigns a fresh `ContainerId` at every
`Start(BlockQuote)` and `Start(Item)`, and opens one leaf for each paragraph, heading, code block or rule:
- **Tight-list items:** their text is not wrapped in a Paragraph event, so the parser starts an implicit paragraph.
- **Leaf spans:** each leaf records its source span, extended to whole lines, and an ordinal. Each item records the
  content pad measured on its first line.
- **Raw blocks:** HtmlBlock, Table, FootnoteDefinition and MetadataBlock become Raw blocks. Their text is the
  source with container prefixes removed. Their inner events are skipped.
- **Gaps:** non-blank text between leaves that no event covers becomes Raw. Link reference definitions are an
  example.
- **Inline HTML:** the tags `u`, `ins`, `strong`, `b`, `em`, `i`, `del`, `s` and `strike` become marks when they
  open and close inside the same block. Other inline HTML, images and footnote references become atoms. An atom
  inside a link keeps the link.
- **Citations:** after a leaf's inline content is built, every `[..@key..]` span that is plain text taken verbatim
  from the source (no escapes, no entities) becomes one citation atom. `\[@x\]` stays text.

### 6.2 Source-preserving save

`persisted(doc)` decides what a save writes. Empty paragraphs exist only while editing, because Markdown cannot
store them. They are dropped unless they are the only leaf of a quote or item, which is written as a bare `>` or
`-`. When an item's first leaf is dropped, its next leaf opens the item. List tightness is recomputed for what is
written.

`serialize(doc)` then walks the persisted blocks once:
- **Verbatim:** a block is copied from `source[src.range]` when it is clean and in its original context. Two
  conditions define that context:
  - every list item it continues was opened by a verbatim leaf, so the source indentation of its lines is still
    right;
  - every item it opens has a measured source pad, so the item's own clean continuations can follow.

  Quotes need no condition. A clean block whose reference link lost its definition is rewritten (the link is then
  written inline) instead of copied.
- **Gaps:** the bytes between two originally adjacent verbatim blocks are copied too. That keeps blank lines, `>`
  continuation lines and link definitions exactly as they were. Only the source's last block, when it is still
  verbatim and still last, carries the file's trailing text.
- **Dirty blocks:** everything else is written canonically (§6.3). The separator before such a block is computed
  from the two paths and their ids:
  - between sibling items, it is a newline in a tight list, otherwise a blank line;
  - inside a tight item, it is a newline when `can_follow_tight` allows it;
  - otherwise it is a blank line that carries only the *shared* prefix. A blank line without `>` between two
    different quote ids keeps them two quotes.

  A Raw neighbour does not change a list's tightness.

### 6.3 Canonical writer

- **Blocks:**
  - Title and Heading are ATX, according to the HeadingMap. A trailing `#` run is escaped.
  - Code is fenced. The fence is backticks, one longer than the longest backtick run inside, with a minimum of
    three. If the info string contains a backtick, the fence is tildes instead.
  - A Rule is `---`, or `***` directly after a `-` marker.
  - A Paragraph gets its container prefixes:
    - `> ` for each quote;
    - a marker plus a content indent for each list level. Ordered markers are numbered in display order.
    - Continuation lines get the continuation prefix.

    **Content indents come from the markers actually written in this save** (or the measured source pad of a
    verbatim item), never from stale copies on the leaf.
  - A task item writes `[ ]` or `[x]` after its marker.
  - Raw text is written line by line with the continuation prefix.
- **Inline:** runs are written in one pass with an open-span stack. Spans with longer extents are opened first, so
  nesting is minimal. Inside one style the order is `~~`, then `**`, `*`, `<u>`.
  - **Links** keep their form: inline `[text](url "title")` (with `<..>` around URLs that contain spaces or
    parentheses), autolink `<url>`, email `<me@example.com>`, and reference `[text][label]`, `[text][]` or
    `[text]`. `&` in a destination or title is written `&amp;` when it would otherwise read as an entity. A
    reference whose definition no longer exists is written inline.
  - **Code spans** use a backtick fence longer than any run of backticks inside, plus padding spaces when needed.
  - **Hard breaks** are written as `\` + newline.
  - **Atoms** are written as their source.
  - Text `!` directly before a link's `[` becomes `\!`.
- **Escaping (two levels):**
  - **Line start (both levels):**
    - `#` is escaped when it would open a heading;
    - `>` and `|` are always escaped;
    - `-`, `+` and `*` are escaped before a space or when the line is a thematic break;
    - `=` is escaped on a setext underline;
    - `[ ] ` and `[x]` are escaped where they would form a task box;
    - a digit run followed by `.` or `)` and a space is escaped.
  - **Minimal (first choice):** a character is escaped mid-line only where it could open a construct given its
    neighbours:
    - `` ` `` always;
    - `*` and `~` unless they have whitespace on both sides;
    - `_` when it could flank emphasis;
    - `[` only before `^`, and `]` only before `(` or `[`;
    - `<` only before a letter, `/`, `!` or `?`;
    - `&` only before an entity-like sequence;
    - `\` only before punctuation.

    Reference labels are covered by verification (§6.4).
  - **Full (fallback):** `\` `` ` `` `*` `_` `[` `]` `<` `~` are always escaped, and `&` before an entity.
  - Spaces and tabs at the edges of a line are written as entities only inside a hard-broken paragraph. Edge
    spaces of a block are not written at all (§3.3).

### 6.4 Verify-on-serialize

For each dirty block, the writer tries four tiers in order:
1. delimiters with minimal escaping;
2. delimiters with full escaping;
3. HTML marks (`<strong>`, `<em>`, `<del>`, `<u>`) with minimal escaping;
4. HTML marks with full escaping.

It keeps the first tier whose output, **parsed together with the document's link and footnote definitions**,
gives the same canonical content as the model. Equality uses `flat`, under which citation atoms equal their text.
Reference links are tried in their own form first and then written inline. HTML marks have no flanking rules, so
tier 3 succeeds where delimiters cannot. One example: italic `!` right after `bold` is written `bold<em>!</em>`.

Most blocks take tier 1. On the probe's realistic essay, a dirty block costs 0.05-0.33 ms to write, including its
reparse.

### 6.5 Guarantees

| # | Guarantee | Evidence (probe, §18) |
|---|---|---|
| G1 | Open then save, with no edit, is byte-identical. This holds for a BOM and for CRLF. | `untouched_document_round_trips_byte_for_byte`; `crlf_and_bom_round_trip` (now also asserts block 0 of a BOM file is the Title, and every line ending after an edit is CRLF); every corpus file in `edit_sequences.rs` |
| G2 | Locality: an edit rewrites only edited blocks and the separators next to them. Clean neighbours inside lists and quotes stay verbatim. | `editing_one_block_rewrites_only_that_block`, `book_insert_is_one_undo_step_and_keeps_bytes_elsewhere` |
| G3 | Structural round trip: `parse(serialize(D))` has the same **skeleton** as D for every document the editor can reach. The skeleton is kinds, container nesting with ids renamed by first appearance, list kind, task state and tightness, and canonical content. | `edit_sequences.rs`: `verify` after every command of 3,000 random 40-command sequences (120,000 commands); proptest `block_sequence_round_trip` (now `normalize` + `verify`) and `inline_round_trip`, 20,000 cases each |
| G4 | Canonical fixpoint: if `S = serialize(D)`, then rewriting every block of `parse(S)` gives S again. | proptest |
| G5 | Undo to the opened state saves byte-identically. Redo-all gives the final text again. | `edit_sequences.rs` (every sequence); `typing_groups_and_undo_restores_bytes` |
| G6 | Save-time check in production: `markdown::verify(doc, saved)` compares skeletons before writing. EssayView adds two app-level checks. `cb_text::md::cite_keys(saved)` must equal the citation keys of the model, and the count of `cb://entry` links must be preserved. On a mismatch, the failing blocks are rewritten in tier 4. If the check still fails, they are written as plain source text, a `codec_fallback` log line records it, and the case is kept for a regression test. | design; `verify` is exercised by the fuzz. Parse of 50k words is 1.5 ms in release. |
| G7 | The app's syntax survives: `[@key]` citations are never escaped, and reconcile reads every key. | `pandoc_citation_keys_survive_editing_their_paragraph`, `citation_atoms_match_the_apps_citation_scanner`, `minimal_escaping_keeps_ordinary_text_readable` |

Known normalizations. They are all deliberate and listed in the user guide's "How your Markdown is saved":
- An edited paragraph is written on one line. Soft breaks become spaces, and the text is not re-wrapped to its
  original width. P1 adds re-wrap at the width the original lines used.
- An edited heading becomes ATX, and `__bold__` becomes `**bold**`.
- An indented code block becomes fenced when edited.
- Spaces, tabs and hard breaks at the edges of an edited paragraph are dropped.
- Empty paragraphs are dropped, except the only paragraph of a quote or item.
- `*` and `+` markers are kept per item. Ordered items are renumbered in display order when an item is edited.
- In a mixed-EOL file, edited blocks use LF.

## 7. Rendering

### 7.1 Paragraph styles

Paragraph styles are data. `Typography` maps each style to these fields:
- size, line height, weight, italic;
- colour token;
- space before and after;
- indent.

The values come from the active theme's prose tokens (Studio: `docs/design/studio-tokens.json`). Document zoom
(80-200%) multiplies size, line height and spacing together.

| Style | Studio tokens (shipping default) | Probe values |
|---|---|---|
| Title | 36 / 44, weight 600 | 32 px, line height 1.25 |
| Heading 1 | 24 / 32, 600 | 28 px, 1.3 |
| Heading 2 | 20 / 28, 600 | 24 px, 1.3 |
| Heading 3 | 17 / 30, 600 | 20 px, 1.35 |
| Normal | 17 / 30, 400, 30 px after | 17 px, 1.5 |
| Quote | 19 / 30 italic, 2 px rule, 22 px inset | 17 px muted, 3 px bar, 22 px inset |
| List | indent 26 per level, item gap 1, muted marker | 28 px per level |
| Code | Cascadia Mono 15 / 22 on a tinted background | 15 px mono, 1.45 |

- **Fonts:** the prose family is Source Serif 4, bundled under the OFL. Georgia is the fallback. Fonts are
  registered with `text_system().add_fonts` **before any document is opened**, because `add_fonts` bumps gpui's font
  generation and clears its whole line-layout cache.
- **Letter spacing:** gpui's `TextRun` has no letter spacing, so the `letter_spacing_em` tokens are not applied
  (§19).
- **Title meta line:** the meta line under the Title ("Draft · Edited 2 minutes ago", studio-ui.md §4.1) is chrome
  that the view paints in a reserved band after the Title block (`set_title_meta`). It is not part of the
  document, it is not selectable, and the caret skips it.

### 7.2 Layout pipeline

For each block, `layout_block` shapes text at that block's own size. Runs come from the inline runs: weight, italic
style, mono family for code, underline for links and `<u>`, strikethrough, and a code background. Each hard line is
shaped with `window.text_system().shape_text(text, size, runs, Some(wrap_width), None)`:
- A hard line of up to 2 KB is shaped in one call. That is about 350 words, which covers almost every paragraph.
  Its rows come from `WrappedLine::wrap_boundaries()`: a row starts at the byte index
  `unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix].index`.
- **A longer hard line is shaped in fixed segments and wrapped by us** (D13, `segment.rs`).
  - **Segments** are about 1.2 KB of text. Each ends where a word starts after a run of spaces that follows a
    letter, digit or sentence punctuation. That position is a UAX#14 break opportunity whose rules need no context
    across the cut, so break analysis per segment equals analysis of the whole line.
  - **Shaping:** each segment is shaped unwrapped with `text_system().layout_line(..)`.
  - **Reuse after an edit:** the previous layout's segment ends are mapped through the edit, using a common
    prefix and suffix of the old and new text, and reused whenever they give a segment of 0.6-2.4 KB. Only the
    segment that contains the edit changes text. Every other segment keeps its text and runs, so `layout_line`
    returns the same `Arc<LineLayout>`: the old layout is held during re-layout, and gpui's `keep_held_layouts`
    keeps it cached. The UAX#14 break analysis of a segment is cached with it and reused when the `Arc` is the
    same.
  - **Wrap:** a port of gpui 0.3's `compute_wrap_boundaries` (`line_layout.rs:373`) runs over the concatenated
    glyph positions, offset by each segment's x origin. It uses the same greedy overflow rule, the same
    `icu_segmenter` 2.4 line breaker filtered to glyph starts, and the same treatment of spaces and long words. A
    long paragraph therefore wraps exactly as gpui would wrap it whole, and it does not change when it grows past
    2 KB. The wrap is a linear pass over glyph positions, with no shaping.
  - **Rows of a long line** carry `x0`, the x of their first glyph within the line. `x_for` and hit-testing map
    through the segment that contains the offset or x. At a segment's last glyph, hit-testing compares against the
    glyph's end, as the whole-line layout would.
  - **Paint:** each visible row is shaped on its own with `shape_line` and painted (§7.4). That is a cache hit
    while the row's text and runs are unchanged. A re-wrap that cascades through the rest of the paragraph
    re-shapes only the rows on screen.
  - **Rejected variant, measured:** *row-aligned* segments start each segment at a true row start and reuse gpui's
    `shape_text` wrap and paint. They keep the median low (0.6 ms at 5,000 words). But an edit moves row breaks
    over a heavy-tailed distance, because greedy re-wrap behaves like a random walk on the shift. In the
    equivalence test, one 11-byte insertion moved rows over 5 segments and a bold toggle over 14. Every segment
    the cascade reached was re-shaped, so the worst case stayed at whole-paragraph cost: a 3.8 ms spike at 2,000
    words, and about 17 ms projected at 10,000.
  - **Caveats:**
    - Shaping does not cross a segment boundary, which is a space followed by a word, so there is no kerning
      across that space.
    - Bidi is resolved per segment.
    - Painted glyphs come from the row's own shaping, and the caret from the segment's. They agree except for
      context-dependent shaping across a row start, which is a space for prose.
    - Positions within a long line are kept in f64 (segment origin plus local x). gpui's whole-line layout keeps
      f32 x, which resolves only 1/64 px at 100,000+ px along a 5,000-word line. Where a row's width is within
      that of the wrap width (a tie), our wrap can keep or wrap one word differently than gpui would. Measured: 2
      distinct tie rows in 400 random edit rounds, both exactly at the wrap width in gpui's arithmetic. Our layout
      does not depend on its history: incremental and fresh layouts were identical in all 400 rounds.
- **Row records:** each row records whether it ends a hard line, which matters for caret affinity at soft wraps.
- **Atoms are painted from a display string** (`display.rs`). gpui has no placeholder runs, and shaping U+FFFC
  through font fallback paints an "OBJ" box. Each block therefore keeps a display text in which every atom is
  replaced by its label, with a model<->display offset map in the `BlockLayout`. The label is shaped as one run
  with its own colour.
  - **Citation atoms** use the short form in the user's cite style ("(Graver 2007)"), muted, from
    `set_atom_labels`. EssayView resolves them through `resolve_cite_key`, and an unknown key reads
    "(source missing)". The atom that ends a quotation's attribution paragraph (§12.5) has an empty label: the
    attribution already names the source (studio-ui.md §4.1).
  - **Images** show their alt text in a chip with `background_color`. Footnote references show a superscript-styled
    number (P1). Other inline HTML shows its tag name.
  - Caret movement, hit-testing and selection treat a label as one grapheme. The label cache epoch is part of the
    layout cache key.
- **Cache policy:**

  ```rust
  enum Piece { Wrapped(WrappedLine), Long(LongLine { segs: Vec<LongSeg { start, x0, layout: Arc<LineLayout>, breaks }> }) }
  struct BlockLayout { rev, width, zoom, label_epoch, m: Metrics, pieces: Vec<Piece>, rows: Vec<Row { start, end, y, x0, .. }>,
                       display: DisplayMap, text, runs, seg_ends, text_height, height, text_origin }
  cache: HashMap<BlockId, Rc<BlockLayout>>   // bounded by total glyphs (2M), not by block count
  ```

  - `WrappedLine` is not `Clone`, so entries are `Rc<BlockLayout>`.
  - A stale entry is replaced in place, and it is held until the new shaping returns. Unchanged lines and
    segments therefore hit gpui's cache, and the stale entry's segment ends are reused (§7.2).
  - **A width change invalidates lazily.** gpui keeps held unwrapped layouts, so a re-wrap at a new width skips
    DirectWrite: a resize frame costs 0.34 ms (§13).
  - Entries are dropped only on zoom, font or `add_fonts` changes.
  - Colours are not in gpui's cache key. A theme change therefore re-calls `shape_text` with the new palette and
    hits the cache. No theme epoch is needed in our key.
  - The bound is 2 million glyphs, because a 5,000-word block holds about 30k glyphs and a count of blocks is the
    wrong unit.
- **Rule and Raw blocks:**
  - A Rule paints a 1 px line.
  - A Raw block is shaped in mono at 14 px with a tint and a "Markdown" chip. It is read-only, and P1 adds an
    "Edit as Markdown" dialog.
  - A Raw(Table) block is laid out as a grid in P1, by parsing its source with pulldown-cmark.

### 7.3 Virtualization and scrolling

The scroll position is an anchor `{block, offset}`: the distance from the top of the anchor block to the top of the
viewport. Every block has a height in a **height sum tree** (`heights.rs`, on `gpui_sum_tree` 0.3, already in the
dependency tree). The height is the real height once the block is laid out. Before that it is an estimate: the line
count from characters times an average advance (0.5 em) over the wrap width. P1 refines the estimate with
`TextSystem::line_wrapper`.

**Prepaint**, in order:
1. Normalize the anchor through the sum tree, in O(log n), with no shaping of the blocks it crosses.
2. **Clamp the bottom:** the end of the document stops at mid-viewport. The probe verifies that a scroll 5,000 px
   past the end leaves the anchor 38 px into the last block, so the viewport is never blank.
3. Place blocks from the anchor until the bottom of the viewport plus 200 px, with one block of overscan above.
   Shaping in one frame is capped at 6 ms: blocks past the cap are drawn from estimates and finished on the next
   frame.
4. Store `visible: Vec<Placed { id, ix, origin, layout }>` for hit-testing and the input handler.

When a placed block's real height differs from its estimate, the sum tree is updated. Blocks above the anchor never
move the viewport, because the anchor is block-relative.

**Scrollbar (P0):** the view implements gpui-base's `ScrollbarHandle`:
- `content_size` is the sum tree total;
- `offset` is the anchor's absolute y;
- `set_offset` seeks the sum tree to the block at that y.

Dragging the thumb therefore lands directly on the target block. A cold jump costs about 1.6-1.8 ms and shapes 4-9
blocks (§13), where an unestimated walk would cost 60-128 ms. Idle time refines estimates in 2 ms slices, so the
thumb settles. Shaping all 480 blocks of the realistic essay takes 85 ms cold, which is about 43 slices.

**Persisted scroll** is `(block ordinal, offset at 100% zoom)`, never pixels, so it survives zoom and width changes.

**Autoscroll** runs after edits and caret moves:
- If the caret block is near the visible range, the anchor is adjusted so that the caret row is inside the viewport.
- For a far jump (Ctrl+End, find), the anchor is set to the caret block, with the caret a third of the way down.
- While dragging a selection past the viewport edges, a 16 ms timer scrolls (P0).

### 7.4 Paint order

1. Quote bars: one per quote container, spanning the full block height so they join.
2. Code and Raw backgrounds, and the related-paragraph tint.
3. Selection quads: per row, extended by 0.35 em at a row end when the selection continues. Selected ranges are
   looked up in a `HashMap<BlockId, Range>`, not scanned.
4. Search highlights.
5. Text backgrounds (`paint_background`; inline code), then text (`paint`). A hard line wrapped by gpui is painted
   as one `WrappedLine`. A long line is painted per row through `shape_line` (§7.2). Hard lines and rows outside
   the content mask are skipped (culling).
6. List markers: bullet glyphs by depth, computed numbers, checkbox outlines.
7. Spell underlines. Studio uses a 1 px **dotted** underline (studio-ui.md §4.1), which is painted as quads,
   because gpui's `UnderlineStyle` has only solid and wavy.
8. Critique frames.
9. Focus-mode fade. `with_element_opacity` is `pub(crate)` in gpui 0.3, so faded blocks are re-shaped with faded
   colours. That hits the layout cache, because colours are not in the key.
10. Marked-text underline (the IME composition, 1 px).
11. The caret: 2 px wide, the caret token colour, one line height tall. A Rule or Raw block with the caret on it is
    painted selected instead.

All of it is painted inside `with_content_mask(bounds)`.

## 8. Interaction

### 8.1 Hit-testing

`Shared::hit_test(point)` finds the placed block whose band contains y. If there is none, it uses the last block.
Within the block, `BlockLayout::hit` takes the row as `floor(y / line_height)` and the offset as
`closest_index_for_x` on the row's line or segment, clamped to the row and mapped from display to model offsets. It
returns Upstream affinity at a soft-wrap end.

Mouse handling:
- **Click counts:** a click places the caret; a double click selects a word (word-bound segments); a triple click
  selects the block.
- **Shift+click** extends the selection.
- **Drag** extends the selection, with autoscroll past the edges.
- **Right button:** the caret moves to the hit point unless the point is inside the selection. DocElement's
  listener runs before an enclosing `ContextMenu` wrapper's (bubble order), so the menu builder reads the caret
  from the editor (§12.3).
- **Checkbox clicks** toggle the item.
- **Ctrl+click** on a link emits `LinkClicked`. A plain click places the caret, as in Word.
- **Every mouse down commits an open IME composition** (§8.4).

### 8.2 Caret and vertical movement

The caret is drawn at `layout.position(offset, affinity)`, which is the top of its row. Up and Down keep a **goal x**
in column coordinates. Moving to the previous or next visual row can cross into another block of a different size or
indent. The target block is laid out on demand, and `offset_at(row, goal_x - text_origin.x)` gives the offset. The
goal survives consecutive vertical moves and resets on any other move.

The probe test moves Title (32 px), then Heading (24 px), then a wrapped paragraph's two rows, then a list item
(28 px indent), and back. It lands on exact offsets and returns to the original x.

- **Blink:** 530 ms on, 530 ms off. Blinking pauses for 500 ms after input and stops when Settings > Caret blink is
  off or reduce motion is on.
- **Home and End** go to the visual row edges, with Upstream affinity for End on a wrapped row.
- **Ctrl+Home and Ctrl+End** go to the document edges.
- **PageUp and PageDown** move the goal by the viewport height minus one line.

### 8.3 Editing semantics (Word parity)

- **Enter** splits the block at the caret.
  - At the end of a heading, it makes a Normal paragraph ("style for following paragraph").
  - **Anywhere in the Title**, the tail becomes a Normal paragraph. At offset 0 of a non-empty Title, a new empty
    paragraph is inserted *after* the Title, so the Title stays first (I5).
  - In a list item's first leaf, it starts a new sibling item that takes the rest of the item, with an unchecked
    box if the item was a task.
  - **In an empty list item**, it moves the item out one level. At the top level, that leaves the list.
  - In Code, it inserts a newline.
  - On a Rule or Raw block, it inserts an empty paragraph after the block.
- **Shift+Enter** inserts a hard line break. It does this in paragraphs only; elsewhere it acts as Enter.
- **Backspace at the start of a block**, in this order:
  1. In a list item's first leaf, it removes the bullet. The leaf and the rest of its item join the previous
     sibling item as continuation content, or leave the list if there is no previous sibling.
  2. In a quote, it removes the innermost quote.
  3. In the first block, a heading becomes Normal.
  4. **After a Rule or Raw block, it selects that block.** Backspace again removes it.
  5. After Code, or when the current block is Code, the caret moves; nothing merges. An empty paragraph on either
     side is removed instead.
  6. After an empty paragraph, it removes that paragraph and keeps this block's style.
  7. Otherwise it merges the block into the previous one. The caret goes to the junction. If the merged block
     opened list items, the rest of those items continues the previous block's items, or leaves the list.
- **Delete at the end of a block** mirrors Backspace.
- **On an atomic block** (the caret is on a Rule or Raw block):
  - Backspace and Delete remove it;
  - typing, paste and IME start a new paragraph after it.
- **Tab and Shift+Tab** in a list item nest it under the previous sibling item or move it out one level. A nested
  list that joins an existing one keeps its numbering; a new one starts at 1. Outside a list, or on the first item
  of a list, `indent`/`outdent` return `false` and the view calls `cx.propagate()`, so focus traversal works (§14).
- **Typing over a selection** replaces it. A cross-block replacement merges as in §4.
- **Paragraph styles:**
  - Title applies only in the title slot of a TitleFirst document.
  - Heading styles are disabled on task items.
  - Style changes skip Rule, Raw and Code blocks.
- **Multi-line text into the Title** (paste, IME): the first line stays in the Title, and the rest becomes Normal
  paragraphs after it.
- **Links and code at a span's end:** typing after a link does not extend the link. Typing after an inline-code span
  does not continue the code (a design rule the probe does not yet implement). To type inside a code span, place the
  caret inside it.

### 8.4 IME and the platform input handler

`RichTextView` implements gpui 0.3 `EntityInputHandler`. `DocElement::paint` calls
`window.handle_input(&focus, ElementInputHandler::new(bounds, view), cx)`, which registers only while the view is
focused. On Windows, gpui uses IMM32 only and always passes `None` ranges. It places the candidate window at
`bounds_for_range(selected).origin.y + height / 2`, so returning the full caret-row rectangle is correct.

**State.** `marked: Option<(BlockId, Range<usize> /* bytes */)>`. All platform ranges are UTF-16 offsets within the
*IME block* (D10). The IME block is the composition's block while one is open, and otherwise the caret block.

**Commit rules.** These all commit an open composition first, keeping its text and squashing it into one undo step:
- any selection change that does not come from the input handler (mouse down or drag, arrow keys, every command);
- programmatic inserts;
- undo and redo;
- blur.

The real crate also asks Windows to finish the composition (`ImmNotifyIME(NI_COMPOSITIONSTR, CPS_COMPLETE)`).
gpui does not expose that, so it is an upstream request (§19). Until then, the platform's next update after a
commit is ignored, because it no longer matches the marked range.

**Methods:**
- `selected_text_range` returns the selection when it lies within one block, and otherwise a collapsed range at
  the head.
- `replace_text_in_range(range, text)` replaces the marked range if there is one, else the platform `range` (only
  for a single-block selection), else the selection. Typing arrives here: WM_CHAR and committed IME text alike.
  An empty replacement with nothing selected adds no undo step.
- `replace_and_mark_text_in_range` behaves as follows:
  - **On the first update**, it moves the caret into a text block if it is on a Rule or Raw block (a new paragraph
    after it), and it opens a composition group. If the selection spans blocks, deleting it is the first step of
    that group.
  - It then replaces the marked range, stores the new marked range in bytes, and applies the platform's selection
    inside the preedit.
  - An empty preedit cancels the composition, which leaves no undo step.
- `unmark_text` commits.
- `bounds_for_range` returns the caret-row rectangle in window coordinates for the IME block, from the last frame's
  `visible` list.
- `character_index_for_point` hit-tests, and returns `None` outside the IME block.
- `accepts_text_input` returns `!read_only`, so the IME is disabled in read-only documents.
- `window.invalidate_character_coordinates()` is called after every edit, caret move and scroll.
- After programmatic edits (Book inserts, Replace All), the view calls `window.notify_text_input_changed` and
  `notify_text_selection_changed`. These are new gpui 0.3 APIs. They are a no-op on Windows today, but they keep the
  editor TSF-ready.

**Composing events.** While a composition is open, the view emits `Edited { composing: true }`. EssayView skips
autosave, spell-check, word count and related-paragraph queries until a non-composing `Edited`, so uncommitted
preedit is never saved, spell-flagged or sent to the Margin.

The marked range is painted with a 1 px underline (P0; the probe stores but does not paint it).

### 8.5 Clipboard

gpui 0.3 on Windows reads and writes only text, plus a private "GPUI internal metadata" format
(`ClipboardItem::new_string_with_metadata`). There is **no CF_HTML or RTF**. In P0, copying from the editor into Word
or Google Docs therefore pastes plain text, without formatting, and pasting from a browser gives plain text.

- **Copy and Cut** write `ClipboardItem` text in two forms:
  - the **plain text** of the selection (blocks separated by newlines; atoms as their labels), so pasting into
    other apps reads naturally;
  - a metadata entry with the **Markdown of the fragment**, written by `markdown::fragment::to_markdown`.
- **Paste with our metadata** inserts the fragment with its formatting, as one transaction. Container ids are
  renamed on insert.
- **Paste of external plain text** puts each line into its own paragraph, as Word does. Markdown syntax is not
  interpreted.
- **Paste Markdown** (context menu, and Ctrl+Shift+Alt+V) parses the clipboard text as Markdown.
- **Ctrl+Shift+V** pastes plain text even when our metadata is present.
- **P1: Windows CF_HTML writer and reader.** The writer emits HTML generated from the Markdown fragment with comrak.
  The reader converts HTML to a fragment, keeping marks, links and lists. This is Windows-specific code under the UI
  `unsafe` and DAG rules (§19).

### 8.6 Find and replace

The engine is `cb_richtext::find`. It searches block texts (case-insensitive by default, optionally whole word or
regex in P1) and returns `Vec<(BlockId, Range<usize>)>`. Atoms never match, and Raw blocks are searched read-only.
The find bar is in cb-ui-editor and uses a gpui-kit `Input`.
- Matches become a `Search` decoration layer, and the current match becomes `SearchCurrent`.
- F3 and Shift+F3 move through matches.
- Replace is one transaction per match. Replace All is one transaction for all matches, so a single undo reverts it.
- Matches are remapped through edits, including splits and merges (§4). The search re-runs when edits settle
  (150 ms).

## 9. Decorations API

```rust
pub enum DecorationLayer { Spell, Search, SearchCurrent, Related, Critique, Focus }
pub enum UnderlineKind { Solid, Dotted, Wavy }
pub enum DecorationStyle { Underline(Hsla, UnderlineKind), Background(Hsla), Frame(Hsla), Fade(f32), BlockTint(Hsla) }
pub struct Decoration { pub range: DecoRange, pub style: DecorationStyle, pub key: u64 }
pub enum DecoRange { Inline { block: BlockId, range: Range<usize> }, Block(BlockId) }

impl RichTextView {
    pub fn set_decorations(&mut self, layer: DecorationLayer, items: Vec<Decoration>, cx: &mut Context<Self>);
    pub fn clear_decorations(&mut self, layer: DecorationLayer, cx: &mut Context<Self>);
    pub fn decoration_at(&self, layer: DecorationLayer, pos: Position) -> Option<&Decoration>;   // spelling menu lookup
}
```

- **Storage:** decorations are stored per layer as `HashMap<BlockId, Vec<Decoration>>`. Each transaction maps them
  through its journal entries:
  - a Text step shifts or shrinks ranges, and drops those that become empty;
  - a Blocks step moves ranges through its `Seg` map, so a misspelling in the tail of a split paragraph moves to the
    new block. Only ranges with no image in the map are dropped, and the owner recomputes them.
- **Painting:** decorations are painted from the cached layout rows with `x_for(row, offset)`, so they cost nothing
  when nothing changed.
- **Spell:** cb-ui-editor hashes the text of each changed block 300 ms after edits settle, and never while
  composing. It calls `cb_spell::Speller::check_paragraph` on the background executor, then
  `set_decorations(Spell, ..)` with `Underline(spell, Dotted)`. The `key` indexes the misspelling, so the context
  menu can offer its suggestions.
- **Related-paragraph highlight:** this is `Related`, `BlockTint`, on the paragraph that the inspector's Related
  results refer to. It is set when the inspector shows results for the caret paragraph.
- **Focus mode:** `Focus`, `Fade(0.65)`, on every block except the caret block. It is updated on
  `CaretParagraphChanged` and painted as described in §7.4.
- **Critique (P1):** `Critique`, `Frame`, with the comment id in `key`.

## 10. Toolbar command API

```rust
pub enum ParagraphStyle { Normal, Title, Heading(u8), Quote, Code }
pub enum ListChoice { Bulleted, Numbered, Checklist }
pub enum Command {
    Undo, Redo,
    SetParagraphStyle(ParagraphStyle),        // Quote toggles the Quote container; Code converts to/from a code block
    ToggleMark(Marks),                        // BOLD, ITALIC, UNDERLINE, STRIKE, CODE
    SetLink(Option<Link>),                    // Ctrl+K popover result; None removes the link under the selection
    ToggleList(ListChoice), Indent, Outdent, ToggleChecked,
    InsertRule, InsertCodeBlock, InsertTable /* P1 */,
    SelectAll, ZoomIn, ZoomOut, ZoomReset,
}
pub struct ActiveState {
    pub marks: Marks,                         // on across the whole selection (toolbar "pressed")
    pub mixed: Marks,                         // on somewhere in the selection (toolbar "indeterminate", P1 visual)
    pub style: Option<ParagraphStyle>,        // None = mixed
    pub list: Option<ListChoice>, pub in_quote: bool, pub link: Option<Arc<Link>>,
    pub can_undo: bool, pub can_redo: bool, pub can_indent: bool, pub can_outdent: bool, pub read_only: bool,
    pub title_allowed: bool,                  // caret block is the title slot of a TitleFirst essay
    pub headings_allowed: bool,               // false on task items, Rule, Raw and Code
}
impl RichTextView {
    pub fn run(&mut self, cmd: Command, window: &mut Window, cx: &mut Context<Self>) -> bool;  // false = not applicable
    pub fn can_run(&self, cmd: &Command) -> bool;
    pub fn active_state(&self) -> &ActiveState;   // cached; recomputed on Edited/SelectionChanged
}
```

The toolbar, `cb_ui_editor::toolbar::EssayToolbar`, follows the Studio mockup (`docs/mockups/project/Studio-Write.dc.html`;
42 px high, 30 px buttons, a 124 px style button):
- **History:** Undo, Redo.
- **Paragraph style dropdown:** Normal text, Title, Heading 1-3, Quote, Code.
- **Inline formatting:** Bold, Italic, Underline, Strikethrough, Link.
- **Lists and quote:** Bulleted, Numbered, Checklist, Block quote.
- **Insert menu:** Divider, Table (P1), Image (P1), Quote from Common Book.
- **Zoom:** a zoom percentage control.
- **Find.**

Each control does two things:
- It renders `active_state()`: the Toggle pressed state, the dropdown label, and disabled when `!can_run` or
  read-only.
- It dispatches the actions of §11, so tooltips show the real chords (`Bold (Ctrl B)`).

**Focus stays in the editor.** gpui-component's `Toggle` calls `track_focus` and does not `prevent_default` on mouse
down. gpui's focus-on-mouse-down listener (`div.rs` around line 2890) therefore focuses the toggle before the
toolbar's own bubble-phase handler can stop it. After a click on Bold, typing no longer reached the editor
(`tests/toolbar_focus.rs`). `Button` is safe, because `button.rs` (around line 947) prevents default.

The toolbar is therefore wrapped in `div().capture_any_mouse_down(|_, w, _| w.prevent_default())`. The capture phase
runs before the focus listener. Verified: focus stays, and typed text replaces the selection. Focusable fields stay
outside the wrapper: the zoom percentage field and the find box.

- The **style dropdown** is `Button::dropdown_menu(..)`. Its `PopupMenu` restores `previous_focus_handle` (the
  editor) on dismiss. The menu is built with `PopupMenu::action_context(editor_focus)`, so its items dispatch the
  editor's actions and show their chords.
- Toolbar buttons are not tab stops while the editor is focused. Alt+F10, as in Word, moves focus to the toolbar
  through the Toolbar's roving focus (P1).
- The toolbar subscribes to `RichTextEvent::{Edited, SelectionChanged}` and re-renders. It is a separate view, so a
  keystroke re-renders only the editor and the toolbar (§13).

## 11. Keymap (context `RichText`; replaces the Essay formatting rows of DESIGN.md §9.5)

| Keys | Action |
|---|---|
| `Ctrl+B` / `Ctrl+I` / `Ctrl+U` | Bold / italic / underline |
| `Alt+Shift+5` | Strikethrough (Google Docs chord; Word has none by default) |
| ``Ctrl+` `` / `Ctrl+K` | Inline code / link popover |
| `Ctrl+Alt+1` / `2` / `3` | Heading 1 / 2 / 3 (Word) |
| `Ctrl+Alt+0` | Normal text (Word's Ctrl+Shift+N is the P1 Footnote chord) |
| `Ctrl+Shift+8` / `Ctrl+Shift+7` / `Ctrl+Shift+9` | Bulleted / numbered / checklist (toggle) |
| `Ctrl+Shift+.` | Block quote |
| `Tab` / `Shift+Tab` | Indent / outdent a list item (propagates outside lists, §8.3) |
| `Enter` / `Shift+Enter` | Split block / line break (list continuation is a model rule; no `capture_action` hack) |
| `Backspace` / `Delete` (+`Ctrl` for words) | Delete; select or merge at block edges; unbullet at a list item start |
| arrows, `Ctrl+arrows`, `Home`/`End`, `Ctrl+Home`/`End`, `PageUp`/`PageDown` (+`Shift`) | Move / extend selection |
| `Ctrl+A`, `Ctrl+C`/`X`/`V`, `Ctrl+Shift+V` | Select all, clipboard, paste plain |
| `Ctrl+Z` / `Ctrl+Y` / `Ctrl+Shift+Z` | Undo / redo / redo |
| `Ctrl+F`, `Ctrl+H`, `F3`, `Shift+F3` | Find, replace, next, previous (find bar in cb-ui-editor) |
| `Ctrl+=` / `Ctrl+-` / `Ctrl+0` | Zoom (global rows of §9.5; the shell routes them to the active essay) |
| `Up` / `Down` / `Enter` / `Tab` / `Esc` in context `RichText && completing` | Move / accept / accept / close the `[[` completion list (§12.3) |
| `Ctrl+.`, `Shift+F10`, Menu key | Writing-actions menu at the caret (§12.3) |

Removed: `Ctrl+1..3` (headings). These keys stay free. Word users expect Ctrl+1/2/5 to set line spacing, which we do
not offer.

The keymap conflict test (`cb_ui_kit::keymap_conflicts`) runs on the merged set. `RichText` is a child context of
`Essay` in `CONTEXT_PARENTS`. Shifted chords are registered with `KeyBinding::load`, as studio-ui.md §9.3 requires.

## 12. Integration with Common Book

### 12.1 EssayView over RichTextView

`EssayView` owns an `Entity<RichTextView>` and the toolbar, and keeps its §4.18 role. API changes, each needing a
contract note:

| Old (§4.18) | New |
|---|---|
| `insert_at(at: Option<Range<usize>>, text: &str, ..)` | `insert_markdown_at(at: Option<Anchor>, md: &str, ..)` parses the payload from `core.format_insert` with `markdown::parse_fragment`. It calls `insert_blocks_at` for block payloads and `insert_inline_at` for inline ones (citation key, inline quote, link). It is one undo step, it does not take focus, and it commits an open composition. `at = None` uses the stored anchor. |
| `stored_caret() -> Range<usize>` | `stored_anchor() -> Anchor`, taken when the editor loses focus and mapped through later edits by `resolve_anchor` |
| `selection(cx) -> Option<(Range<usize>, String)>` | `selection_text(cx) -> Option<(DocRange, SelectionText { plain, markdown })>` |
| `current_paragraph(cx) -> Option<(Range<usize>, String)>` | `current_paragraph(cx) -> Option<(BlockId, String)>`, which is plain text with atom labels. `EssayEvent::ParagraphIdle` is unchanged, and it is not emitted while composing. |
| `show_critique(&[CritiqueComment])` with byte ranges | Comments are anchored in `EssaySnapshot.plain`, the plain text with a block map (`Document::plain_text_with_map`). The view maps them to `DecoRange`s. |
| `reload_from_disk(text)` | `load_document(text, heading_map)`, the only history reset (explicit user choice) |

### 12.2 Save, autosave, journal and snapshots

On `RichTextEvent::Edited { composing: false }`, EssayView marks the document dirty and bumps its revision. After
the debounce of DESIGN.md §9.3 it does the following:
1. Takes a `DocSnapshot`: `Vec<Arc<Block>>` plus the `Arc<str>` source, a pointer copy (D12). The probe still clones
   blocks, which costs 0.12 ms for 50k words.
2. On the background executor, runs `serialize`, then the save-time checks (G6).
3. Calls `CoreApi::save_doc` and `RecoveryRegistry::update` with the text.

Word counts and the outline come from `cb_richtext::count` and `outline`, cached per block revision, so the work is
incremental. Snapshots (P1) load text and Restore it as one `replace_all` transaction, so Restore can be undone.

### 12.3 Providers, menus and popovers

The gpui-component LSP-style providers belonged to `EditorState`, which essays no longer use. They become our own UI.
A gpui-component `Popover` or a focus-trapped `CaretPopover` takes keyboard focus when it opens (gpui-base
`PopoverState::move_focus`). Anything that must keep receiving the user's typing is therefore not focusable.
- **`[[` completion:** after typing `[[`, the view emits `TypedTrigger { trigger: "[[", at }`.
  - EssayView renders a **non-focusable** list (420 px) inside
    `deferred(anchored().position(view.bounds_for_position(at).bottom_left()))`. It looks like studio-ui.md's
    `CaretPopover`, without the focus trap.
  - The editor keeps focus and the key context `RichText && completing`. Up, Down, Enter, Tab and Esc are bound
    there to completion actions, which is the pattern gpui-component's Input completion menu uses. Typed text keeps
    flowing into the document and filters the list.
  - Accepting replaces `[[prefix` with the formatted link, as one transaction, then calls `record_insertion`.
  - For accessibility, the list is announced through the editor's node: Role ListBox, with the active item as its
    active descendant (P1).
- **Citation hover:** the view emits `Hover { at, link_or_atom }` after a 500 ms dwell. EssayView shows a tooltip
  from `resolve_cite_key`, using studio-ui.md §4.1's copy.
- **Context menu (right click):** the editor is wrapped in `ContextMenuExt`. DocElement has already moved the caret
  to the clicked word (§8.1), so the builder reads `decoration_at(Spell, caret)` for spelling suggestions.
- **Writing actions at the caret (`Ctrl+.`, `Shift+F10`, Menu key):**
  - `ContextMenuExt` opens only at the pointer or at the trigger element's corner, so EssayView instead builds
    `PopupMenu::build(..).action_context(editor_focus)`.
  - It renders the menu in `deferred(anchored().position(caret_rect.bottom_left()))` and restores focus to the
    editor on `DismissEvent`.
  - The items are spelling suggestions, then Add to dictionary; then Save to Common Book, Discuss and Find sources
    (Critique is P1); then Cut, Copy, Paste and Paste Markdown.
- **Insert picker (`Ctrl+;`):** it is a real `CaretPopover` with its own `Input`, which correctly takes focus
  (studio-ui.md §4.6). Its insert uses the stored anchor.
- **Preview (Ctrl+Shift+M):** WYSIWYG makes the reader preview redundant. The chord becomes "Show Markdown source",
  a read-only `TextView` of the serialized text (P1).

### 12.4 Other file kinds

- **`.txt`:** opens with `SourceFormat::PlainText`. Each line is a paragraph, marks and paragraph styles are
  disabled, and save writes lines with the original EOL.
- **Lossy (non-UTF-8) files:** `set_read_only(true)`. Selection and copy work; commands, input and the IME are
  rejected (`accepts_text_input` is false).
- **External change:** handled as in DESIGN.md §9.3, with Reload going through `load_document`.

### 12.5 Contract changes requested from other documents

| Where | Change |
|---|---|
| DESIGN.md §5 `documents` table, §4.1 `DocMeta`, §4.16 `CoreApi` | `documents.heading_map TEXT NULL CHECK (heading_map IN ('title_first','plain'))`. `DocMeta.heading_map: Option<cb_types::HeadingStyle>`. `CoreApi::set_heading_map(doc, HeadingStyle) -> Pending<()>`. EssayView writes the detected map on the first open and after "Use a title". FakeCore and the conformance suite cover it. |
| DESIGN.md F4 (line ~95) and `format_insert(BlockQuote)` | The block-quote insert is the quote, then an empty `>` line, then the attribution as its own paragraph in the same quote: `> Quote text.` / `>` / `> — Seneca, *Moral Letters* 13 [@seneca-letters-13]`. The old form, `> - Seneca, ..`, is a bulleted list nested in the quote and would draw a bullet. An "attribution paragraph" is a quote paragraph that starts with U+2014 and ends with a citation atom. Its final atom paints nothing (§7.2). The reconcile and export tests change to the new text. |
| DESIGN.md §10, §12 | Replace the Essay rows of §10 with §13's budgets. Add the bench-guard rows of §13. |
| DESIGN.md §4.18 / studio-ui.md §2 | The sidebar, notes list, inspector and status bar are wrapped in `AnyView::cached(..)` (gpui 0.3 `view.rs`), so an editor `notify` does not re-render them. |
| studio-ui.md §4.1 `[[` completion, §2 `CaretPopover` | The `[[` list is the non-focusable variant described in §12.3. A focus trap would take the user's typing away from the document. |
| studio-ui.md §4.1 spelling | The `Underline(.., Dotted)` decoration style exists for it (§9). |

## 13. Performance plan and budgets

Measured by the probe in release, with real DirectWrite shaping in a gpui `TestPlatform` window, on this PC
(i7-14700F). TestPlatform excludes D3D11 draw and present, the rest of the Studio window, and vsync pacing. Plan
for about **1 ms of GPU and present on top**, and about 2-4 µs per word of re-shaped text. Two corpora are used:
- **realistic** (`tests/perf_review.rs`): 50,205 words in 480 blocks. Paragraphs are 70-240 words, about 4% of words
  are bold or italic, and there are headings, lists and quotes.
- **uniform** (`tests/view.rs`): 92,520 words in 3,000 identical blocks.

The quiet-machine figures are from the final run of this revision (`perf_review_release_v5.log`,
`perf_long_v5_10k.log`, `perf_release_v5.log`). A machine loaded by parallel rustc builds (about 60% CPU) measured
2-2.4x slower in the first review run (`perf_review_release.log`).

| Metric | Budget | Measured (quiet; one dispatch + one frame) | Mechanism |
|---|---|---|---|
| Parse Markdown -> model | 20 ms | realistic 1.5 ms; uniform 1.6 ms | one pulldown-cmark pass with offsets |
| Open + first frame | 150 ms (user); cold start 600 ms | realistic 3.9 ms; uniform 3.5 ms | virtualization: 6 blocks shaped |
| Keystroke to frame, 50k-word essay | 8 ms (user); 4 ms p99 (CI) | realistic median 0.49 ms, p95 0.53 ms; uniform median 0.18 ms, p95 0.21 ms (loaded, first run: 1.27 / 1.60 ms) | Text step on one block; that block re-shaped; cache for the rest |
| Backspace / Enter / Ctrl+B / arrows | 4 ms | 0.50 / 0.18 / 0.16 / 0.18 ms median | Blocks step of 1-2 leaves |
| Keystroke in one long paragraph | 4 ms p99 up to 10,000 words | **with D13:** 500 words 0.47-0.54 ms median; 1,000 words 0.52-0.58; 2,000 words 0.62-0.68 (max 0.85); 5,000 words 0.79-0.87 (max 1.43); **10,000 words 1.09-1.18 (max 1.88)**. Before D13: 1.0 / 1.8 / 3.4 / 8.6 ms (5,000 words p95 12.7). Rejected row-aligned variant: 5,000 words 0.6 ms median, but 3.8 ms spikes at 2,000 words (§7.2). | fixed segments, our wrap, per-row paint (§7.2) |
| Enter / Backspace merge at the end of a 10,000-word paragraph | 4 ms | 1.3 / 0.84 ms | one split or merge; segments reused |
| Poem (300 hard lines) / code block (1,500 lines) | 4 ms | 0.24-0.27 / 0.55-0.57 ms median | gpui caches each hard line while the old layout is held |
| Resize (re-wrap visible blocks) | 8 ms | 0.32 ms median, 0.38 ms p95 | held unwrapped layouts skip DirectWrite |
| Zoom step | 16 ms | 1.4 ms median, 1.9 ms max (glyph rasterization) | zoom drops the cache |
| Wheel scroll (78 px/frame) / page scroll (880 px) | 8 ms per frame | 0.20 / 0.87 ms median; p95 0.53 / 1.11 ms | anchor + estimates |
| Cold jump (scrollbar drag, restored position) | 8 ms | 1.6-1.8 ms, 4-9 blocks shaped (was 60-128 ms and 329 blocks before estimates) | sum tree (§7.3) |
| Serialize (background) | 10 ms | clean 0.1 ms; after edits 0.27 ms (about 0.05-0.33 ms per dirty block) | source splice + per-block verify |
| Save-time check (G6) | 10 ms, background | parse 1.5 ms + skeleton compare | `verify` |
| Snapshot for autosave | 1 ms, main thread | 0.12 ms by cloning (probe); a pointer copy with `Arc<Block>` | D12 |
| Idle frame (blink) | 1 ms | 0.15-0.16 ms, with 30 or 500 layouts held; 0.15 ms with a 1,500-line code block visible (0.69 ms before culling); 0.16 ms in a 10,000-word paragraph | layouts held; paint of visible rows only |

Plan:
1. **Index structures:** an O(1) id->index map rebuilt only after Blocks steps; a display-number cache per list run;
   a `HashMap` of selected ranges for paint; the height sum tree.
2. **No whole-document passes per keystroke:** counts, outline and spell are per block and keyed by revision, and the
   outline is recomputed only when a heading changes.
3. **Layout cache:** lazy invalidation on width change, dropped only on zoom or font change, bounded by 2M glyphs
   (§7.2). Fonts are registered before the first document opens.
4. **Paint culling:** hard lines and long-line rows outside the content mask are skipped. In the probe, an idle frame
   with a 1,500-line code block visible went from 0.69 ms to 0.16 ms.
5. **Sibling views cached:** see §12.5. Measure in the real app with gpui's `profiler` feature
   (`FrameTimingCollector`), including present.
6. **Background save:** snapshot serialization happens off the main thread.
7. **Bench guard:** add rows to `cargo xtask bench-guard`. Each fails CI when it regresses by more than 20% or
   exceeds its budget. Each is measured on the realistic corpus:
   - keystroke in the 50k-word essay;
   - keystroke at the start, middle and end of 2,000-, 5,000- and 10,000-word paragraphs (`perf_long_paragraphs`);
   - Enter in the essay;
   - paste of 1,000 blocks;
   - page-down scroll, and a cold scrollbar jump;
   - an IME round trip;
   - serialize and verify of 50k words;
   - parse of 50k words.

## 14. Accessibility

- **Keyboard:**
  - Every command is reachable by keyboard and from the palette.
  - Tab outside lists propagates, so focus can leave the editor (verified: `indent` returns false and the view
    calls `cx.propagate()`).
  - Alt+F10 focuses the toolbar (P1).
- **Visual settings:**
  - Contrast: caret, selection and decoration colours come from theme tokens.
  - Minimum rendered text follows studio-ui.md (12 px) at any zoom.
  - Caret blink can be turned off.
  - Reduce motion disables blink and smooth scrolling.
- **Screen readers:** gpui 0.3 exposes AccessKit hooks on `Element`: `a11y_role`, `write_a11y_info` and
  `a11y_synthetic_children(&mut self, &mut PrepaintState, &mut A11ySubtreeBuilder)`. These need a non-`None` `id()`.
  - DocElement gets an id and `Role::MultilineTextInput`.
  - It publishes one synthetic `Paragraph` child for each visible block, with its display text and style (heading
    level), plus the text selection.
  - Narrator then reads paragraphs, headings and the caret position.

  These APIs were checked in the gpui source but not exercised by the probe (§19). The manual Narrator smoke test
  of DESIGN.md §9.7 gains these steps: read a heading, move by paragraph, and hear a bold toggle announced.

## 15. Public signatures

```rust
// ---------------- cb-richtext ----------------
pub use model::{Block, BlockId, ContainerId, BlockKind, RawKind, Container, ListItem, ListKind, Document, HeadingMap,
                Eol, SourceSpan, OutlineItem};
pub use inline::{Inline, Marks, Style, Run, Link, LinkKind, RefForm, ATOM_CHAR};
pub use position::{Position, Anchor, Affinity, Selection, DocRange};
pub use step::{Step, Seg};  pub use history::{History, Transaction, EditIntent};
pub use editor::Editor;  pub use commands::{Command, ParagraphStyle, ListChoice, ActiveState};
pub mod markdown {
    pub enum SourceFormat { Markdown, PlainText }
    pub fn parse(src: &str) -> Document;                                   // detects the heading map
    pub fn parse_with(src: &str, format: SourceFormat, map: Option<HeadingMap>) -> Document;   // persisted map
    pub fn parse_fragment(src: &str) -> Fragment;                          // inserts, Paste Markdown
    pub fn serialize(doc: &Document) -> String;
    pub fn persisted(doc: &Document) -> Vec<Cow<'_, Block>>;               // what a save writes
    pub fn skeleton<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> Vec<Skel>;
    pub fn verify(doc: &Document, saved: &str) -> Result<(), VerifyError>; // G6
    pub fn flat(inl: &Inline) -> Inline;                                   // content equality (citations as text)
    pub mod fragment { pub struct Fragment { pub blocks: Vec<Block>, pub open_start: bool, pub open_end: bool }
                       pub fn to_markdown(f: &Fragment) -> String; pub fn to_plain(f: &Fragment) -> String; }
}
impl Document {
    pub fn index_of(&self, id: BlockId) -> Option<usize>;  pub fn block(&self, id: BlockId) -> Option<&Block>;
    pub fn display_number(&self, ix: usize) -> Option<u64>; pub fn outline(&self) -> Vec<OutlineItem>;
    pub fn title_slot(&self) -> usize;
    pub fn word_count(&self) -> usize;  pub fn plain_text_with_map(&self) -> (String, Vec<(BlockId, Range<usize>)>);
    pub fn normalize(&mut self, touched: Range<usize>) -> Vec<(usize, Block)>;
    pub fn debug_check(&self);                                             // I1-I9
}
impl Editor {
    pub fn new(doc: Document) -> Self;
    pub fn doc(&self) -> &Document;  pub fn selection(&self) -> Selection;  pub fn set_selection(&mut self, s: Selection);
    pub fn resolve(&self, p: Position) -> Position;  pub fn anchor_at(&self, p: Position) -> Anchor;
    pub fn resolve_anchor(&self, a: Anchor) -> Position;
    pub fn run(&mut self, cmd: &Command, now: Instant) -> bool;
    pub fn insert_text(&mut self, text: &str, intent: EditIntent, now: Instant);
    pub fn delete_backward(&mut self, now: Instant);  pub fn delete_forward(&mut self, now: Instant);
    pub fn delete_word_backward(&mut self, now: Instant);  pub fn delete_word_forward(&mut self, now: Instant);
    pub fn split_block(&mut self, now: Instant);  pub fn insert_line_break(&mut self, now: Instant);
    pub fn indent(&mut self, now: Instant) -> bool;  pub fn outdent(&mut self, now: Instant) -> bool;   // false = propagate
    pub fn insert_blocks_at(&mut self, at: Position, f: Fragment, now: Instant) -> Position;   // one undo step
    pub fn insert_inline_at(&mut self, at: Position, inline: Inline, now: Instant) -> Position; // one undo step
    pub fn replace_range(&mut self, r: DocRange, f: Fragment, intent: EditIntent, now: Instant) -> DocRange;
    pub fn ensure_text_caret(&mut self, now: Instant);
    pub fn begin_composition(&mut self) -> u64;  pub fn end_composition(&mut self);  pub fn is_composing(&self) -> bool;
    pub fn undo(&mut self) -> bool;  pub fn redo(&mut self) -> bool;
    pub fn active_state(&self) -> ActiveState;  pub fn selected_fragment(&self) -> Fragment;
    pub fn move_left(&mut self, extend: bool); pub fn move_right(&mut self, extend: bool);
    pub fn move_word_left(&mut self, extend: bool); pub fn move_word_right(&mut self, extend: bool);
    pub fn select_all(&mut self);  pub fn to_markdown(&self) -> String;
    pub check_invariants: bool;                                            // debug_check after every transaction
}
pub mod find { pub struct FindOptions { pub case_sensitive: bool, pub whole_word: bool }
               pub fn find_all(doc: &Document, query: &str, o: &FindOptions) -> Vec<(BlockId, Range<usize>)>; }

// ---------------- cb-ui-richtext ----------------
pub struct RichTextView;   // impl Render, Focusable, EventEmitter<RichTextEvent>, EntityInputHandler
pub struct ViewOptions { pub typography: Typography, pub palette: Palette, pub read_only: bool, pub caret_blink: bool }
pub enum RichTextEvent {
    Edited { rev: u64, composing: bool }, SelectionChanged, CaretParagraphChanged(BlockId),
    TypedTrigger { trigger: &'static str, at: Position }, Hover { at: Position, link: Option<Arc<Link>>, atom: Option<Arc<str>> },
    LinkClicked(Arc<Link>),
}
impl RichTextView {
    pub fn new(doc: Document, opts: ViewOptions, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn load_document(&mut self, doc: Document, cx: &mut Context<Self>);           // clears history (contract-checked)
    pub fn editor(&self) -> &Editor;  pub fn snapshot(&self) -> DocSnapshot;  pub fn markdown(&self) -> String;
    pub fn run(&mut self, cmd: Command, window: &mut Window, cx: &mut Context<Self>) -> bool;
    pub fn can_run(&self, cmd: &Command) -> bool;  pub fn active_state(&self) -> &ActiveState;
    pub fn insert_blocks_at(&mut self, at: Option<Anchor>, f: Fragment, window: &mut Window, cx: &mut Context<Self>) -> DocRange;
    pub fn insert_inline_at(&mut self, at: Option<Anchor>, i: Inline, window: &mut Window, cx: &mut Context<Self>) -> DocRange;
    pub fn commit_composition(&mut self, window: &mut Window, cx: &mut Context<Self>);
    pub fn stored_anchor(&self) -> Anchor;  pub fn caret_paragraph(&self) -> Option<(BlockId, String)>;
    pub fn set_decorations(&mut self, layer: DecorationLayer, items: Vec<Decoration>, cx: &mut Context<Self>);
    pub fn clear_decorations(&mut self, layer: DecorationLayer, cx: &mut Context<Self>);
    pub fn decoration_at(&self, layer: DecorationLayer, at: Position) -> Option<&Decoration>;
    pub fn set_atom_labels(&mut self, labels: HashMap<Arc<str>, SharedString>, cx: &mut Context<Self>);
    pub fn set_title_meta(&mut self, meta: Option<SharedString>, cx: &mut Context<Self>);
    pub fn bounds_for_position(&self, at: Position) -> Option<Bounds<Pixels>>;           // popover anchors
    pub fn position_for_point(&self, p: Point<Pixels>) -> Option<Position>;
    pub fn scroll_to(&mut self, at: Position, cx: &mut Context<Self>);
    pub fn scroll_state(&self) -> (u32 /* block ordinal */, f32 /* offset at 100% */);
    pub fn set_scroll_state(&mut self, s: (u32, f32), cx: &mut Context<Self>);
    pub fn set_completing(&mut self, on: bool, cx: &mut Context<Self>);              // key context RichText && completing
    pub fn set_typography(&mut self, t: Typography, cx: &mut Context<Self>);
    pub fn set_palette(&mut self, p: Palette, cx: &mut Context<Self>);
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>);
    pub fn set_read_only(&mut self, on: bool, cx: &mut Context<Self>);
}
impl ScrollbarHandle for RichTextView { /* sum-tree backed: content_size, offset, set_offset */ }
pub mod actions;            // gpui_kit::actions!(richtext, [MoveLeft, .., ToggleBold, StyleHeading1, BulletedList, Undo, ..])
pub fn keymap() -> Vec<KeyBinding>;   // context "RichText" (+ "RichText && completing")
```

## 16. Test plan

| Layer | Tests |
|---|---|
| Model (unit) | Inline: replace and slice invariants, canonical form (edge whitespace), typing style. Steps: `apply` then `inverted().apply` is the identity, maps included. `normalize` repairs each orphan, stale-copy and task case, and `debug_check` (I1-I9) runs after every transaction. `resolve` with removed blocks, stale offsets, mid-UTF-8 offsets and atomic blocks. |
| Edits (unit) | One test per Word rule of §8.3, including: Title Enter at offset 0 and mid-title, Backspace and Delete next to Raw, Rule and Code, unbullet into the previous item, Enter in a parent item, Shift+Tab on a parent, a list toggle on a nested list, Tab outside a list returning false, a composition cancelled with Esc leaving no undo step, and a collapsed mark toggle as an undo barrier. |
| Codec (unit) | The G1-G2 cases; CRLF (every edited line ending is CRLF) and BOM (block 0 is the Title); setext and indented code staying verbatim; HeadingMap detection with front matter and a persisted map; every inline construct and HTML mark; atoms, linked images, and multi-line atoms in quotes; citation groups, including escaped ones; minimal escaping of `snake_case`, `AT&T`, `5 < 6`, URLs and `[@key]`; reference links in their three forms; email autolinks; tilde fences; `&` in destinations; the `!`+link regression; the HTML tiers. |
| Codec (property) | Content round trip, canonical fixpoint and clean bytes on random documents (inline runs over an alphabet of Markdown specials, every block kind, nesting, tasks, code, rules). Documents are normalized and compared by **skeleton**. 512 cases in CI, 20,000 nightly. |
| Edit sequences (fuzz) | `edit_sequences.rs`: random command sequences over a corpus of six essays. The corpus covers citations, front matter, tables, footnotes, nested lists in quotes, loose lists, CRLF+BOM and non-ASCII. The commands are caret and selection moves with unsnapped offsets, typing of Markdown specials, Enter, Shift+Enter, Backspace, Delete, marks, styles, lists, Tab, Shift+Tab, Book quote and citation inserts at fresh or stale positions, undo, redo and IME commit or cancel. After every command, the invariants hold and `verify` passes. Afterwards, undo-all gives the original bytes and redo-all gives the final text. Any panic is a failure. 400 x 25 in CI, 3,000 x 40 nightly. A position property is added: a stored anchor points at the same character after each command whose map keeps it. |
| Codec (corpus) | The CommonMark 0.31 spec examples plus the GFM extension examples, vendored as JSON test data: open then save must be byte-identical for every example. "Dirty all" then save then parse must give the same skeleton, except for the documented normalizations. A corpus of real essays from `testdata/essays/` (anonymized) must round-trip. |
| View (headless, Noop shaping) | The probe's Noop view tests, the two adversarial IME tests and the toolbar focus test, generalized: style sizes, exact caret geometry across sizes, input-handler typing, IME composition and commit on click, Enter/Backspace, mark toggles via the keymap, undo/redo, mouse hit-testing, virtualization counts, far-jump autoscroll, bottom clamp. Additions: drag-select, double and triple click, right click, find highlights, decoration painting geometry, read-only rejection (`accepts_text_input`), `bounds_for_position`, a11y node output, atom labels. |
| View (DirectWrite) | `real_directwrite_shaping`. **Segment equivalence** (`segmented_layout_matches_whole_line_layout`): a 5,000-word paragraph with quotes, parentheses, em dashes, hyphens, slashes and accented words is edited at random (typing, deleting, bold toggles), at 680 and 420 px. After each edit: (1) the incremental and the fresh segmented layouts are identical; (2) both have exactly the rows of one whole-line `shape_text`, except at f32 ties within 0.05 px of the wrap width, which are reported and capped at 1 per 100 rounds; (3) row-end x agrees within 0.05 px, and hit-testing is identical; (4) at most 2 segments are re-shaped. The test runs 60 rounds in CI and 400 nightly (`SEG_ROUNDS`). Fonts: Source Serif 4 registered, and CJK fallback shaping (risk 8). |
| Bench (release, CI guard) | §13 rows |
| Manual | Japanese and Chinese IME (Microsoft IME, TSF): candidate window placement, commit, and a click mid-composition. AltGr layouts (German, Polish) with Ctrl+Alt+digits. Narrator. High-DPI 150% and 200%. Clipboard to and from Word and browsers. |

## 17. Work breakdown (parallel units, disjoint files)

Waves:
- **Wave A:** `rt-scaffold`.
- **Wave B, in parallel:** `rt-markdown`, `rt-edit`, `rt-query`, `rt-layout`.
- **Wave C:** `rt-view`, then `rt-decorations` and `rt-bench`, both in parallel with `essay-toolbar`.
- **Wave D:** `essay-integration`.

| Unit | Owns (exclusive) | Depends on | Acceptance |
|---|---|---|---|
| **rt-scaffold** | Owns these files: `crates/cb-richtext/Cargo.toml`, `src/lib.rs`, `src/model.rs`, `src/inline.rs` (both complete, including `normalize` and I1-I9) and `ui/cb-ui-richtext/Cargo.toml`, `src/lib.rs`. It also writes stubs, with the §15 signatures and `todo!()` bodies, for every other module listed in §2. Its contract notes cover `docs/contracts.md`, the DAG rows, the check-dag allowlist and the `.load_document(` contract check. | (workspace scaffold) | `cargo check --workspace --all-targets` passes. Inline and model unit tests pass: invariants, canonical form, typing style, `normalize` cases. No gpui in cb-richtext. |
| **rt-markdown** | `crates/cb-richtext/src/markdown/**`, `tests/markdown_*.rs`, `tests/roundtrip_prop.rs`, `testdata/commonmark/**` | rt-scaffold | G1-G7 tests pass. The proptests pass at 20,000 cases with skeleton comparison. The CommonMark and GFM corpus is byte-identical on untouched save, and the dirty-all corpus round-trips except for the documented normalizations. HeadingMap detection and persistence. Citations. Minimal escaping. Fragments. `verify`. Parse of 50k words in at most 10 ms in release. |
| **rt-edit** | `crates/cb-richtext/src/{position,step,history,editor,commands}.rs`, `tests/edit_*.rs`, `tests/edit_seq.rs` | rt-scaffold | Every command in §8.3 and §10, with a unit test for each Word rule. Undo grouping (600 ms, barriers, composition groups). Programmatic inserts are one step and keep bytes elsewhere. `resolve`, anchors and Seg maps. The edit-sequence fuzz passes at 3,000 x 40. id->index is O(1). |
| **rt-query** | `crates/cb-richtext/src/{find,outline,count}.rs`, `tests/query_*.rs` | rt-scaffold | `find_all` with case and whole-word options; atoms never match. Outline under both HeadingMaps. Word counts match `cb_text::md::Counts` on the corpus. `plain_text_with_map` round-trips offsets. |
| **rt-layout** | `ui/cb-ui-richtext/src/{layout,segment,typography,cache,heights,display}.rs`, `tests/layout_*.rs` | rt-scaffold | Exact Noop geometry for rows, wraps, `x_for`, `offset_at` and affinity at soft wraps. **Segment equivalence** with Noop and DirectWrite shaping. Atom display maps. Typography from Studio tokens. Cache hits on unchanged rev, width and zoom, and the glyph bound. The sum tree with estimates. A DirectWrite test with Source Serif 4. |
| **rt-view** | `ui/cb-ui-richtext/src/{view,element,input,mouse,scroll,actions,keymap}.rs`, `tests/view_*.rs` | rt-edit, rt-layout, rt-markdown | The probe's view, adversarial-IME and toolbar-focus tests are ported and extended (§16 View row). IME via `TestInput`: compose, commit, unmark, click mid-composition, undo once. Clipboard plain and Markdown. Drag-select with autoscroll. Scrollbar handle. Caret blink and reduce motion. Read-only. `keymap()` passes `keymap_conflicts`. a11y nodes. |
| **rt-decorations** | `ui/cb-ui-richtext/src/decorations.rs`, `tests/decorations_*.rs` | rt-view | Layers set and clear. Mapping through Text steps and Seg maps. Paint geometry from the cached rows; dotted, wavy and solid underlines. `decoration_at`. |
| **rt-bench** | `ui/cb-ui-richtext/benches/**`, `ui/cb-ui-richtext/benches/baseline.json` | rt-view | The §13 rows run under the gpui bench harness on the realistic corpus and stay within budget on this PC. Baselines committed. |
| **essay-toolbar** | `ui/cb-ui-editor/src/toolbar/**`, `tests/toolbar_*.rs` | rt-view (frozen API) | The Studio toolbar of §10, inside the capture-phase wrapper. Pressed, mixed and disabled states come from `active_state`. Each control dispatches the matching action. Tooltips show the chords. Headless tests click each control, assert the model, and assert that **focus stays in the editor** after every click (`toolbar_focus.rs`). |
| **essay-integration** (revises `ui-editor-core`) | `ui/cb-ui-editor/src/essay/**`, `src/providers/**`, `src/spell/**`, `src/find_bar/**`, `tests/essay_*.rs` | rt-view, rt-decorations, rt-query, essay-toolbar | The EssayView API of §12.1 against FakeCore. Inserts are one undo step, do not take focus, and land at the stored anchor. Autosave serializes in the background and verifies (G6, including `cite_keys`), and never saves while composing. The heading map is persisted. Spell, focus and critique decorations. Atom labels from `resolve_cite_key`. The non-focusable `[[` list, hover, context menu and caret menu. Find bar. `.txt` and read-only. Sibling views cached. Bench guard within §13. |

## 18. Probe (de-risking evidence)

Location: `C:\Users\evanp\AppData\Local\Temp\claude\s\868164101209\scratchpad\richtext-probe` (a scratch crate, not
in the workspace). Toolchain 1.100.1 (rust-toolchain.toml), gpui-kit =1.0.0 (gpui 0.3.0), pulldown-cmark 0.13.6,
proptest 1.12. Dev-dependencies: gpui-kit `test-support` and gpui_platform 0.3.0 `bench-support`. Build and test with
`CARGO_TARGET_DIR=<probe>\target cargo test -j 12`.

The probe's source files:
- `src/doc/inline.rs`, `src/doc/mod.rs`: the model, with container ids, `normalize`, list runs and tightness, and
  `debug_check` (I1-I9);
- `src/doc/markdown.rs`: the codec, about 2,100 lines, with citations, tiered writing, `persisted`, `skeleton` and
  `verify`;
- `src/doc/edit.rs`: steps with Seg maps, the journal and `resolve`, history with composition groups, and every
  editor command;
- `src/view/layout.rs`: per-block shaping, the fixed segments of long lines with the wrap port, rows, estimates
  and hit-testing;
- `src/view/element.rs`: the custom gpui `Element`, with virtualization, bottom clamp, painting, mouse and IME
  registration;
- `src/view/mod.rs`: the `RichTextView` entity, actions, keymap and the block-anchored `EntityInputHandler`.

The probe's tests:
- `tests/roundtrip.rs`: the property tests;
- `tests/edit_sequences.rs`: the edit-sequence fuzz;
- `tests/adversarial.rs`: the correctness reviewer's six tests, plus one regression test for the two IME cases
  the reviewer found in scratch runs;
- `tests/view.rs`: the headless gpui tests;
- `tests/perf_review.rs`: the performance reviewer's benches;
- `tests/toolbar_focus.rs`: the toolbar focus test.

Results (this revision; final run logs `final4_debug.log`, `final4_fuzz_debug.log`, `final4_prop20k.log` and
`final4_seg400.log` in the probe directory):
- **Build:** the debug build of the library and all test targets succeeds with no warnings.
- **Unit tests:** 24 of 24 pass (inline 2, markdown 11, edit 11).
- **Adversarial tests:** 7 of 7 pass. The reviewer's six failed before this revision. They cover:
  - a citation key in an edited paragraph;
  - Delete and Backspace next to a table;
  - adjacent quotations staying two quotes;
  - six structural edits that must reopen as the model;
  - IME preedit with a click into another block;
  - stale positions and Tab outside lists.

  The seventh, `ime_on_a_divider_and_over_a_cross_block_selection`, pins the reviewer's two scratch findings:
  - composing on a divider gives exactly one paragraph after it, and undo-all restores the file;
  - an explicit-range replace or composition over a cross-block selection deletes the selection, and one undo
    restores both blocks.
- **Edit-sequence fuzz:** passes at 400 x 25 (CI default), and at **3,000 seeds x 40 commands = 120,000 commands**
  (37.1 s, debug, invariants checked after every transaction). For every seed:
  - `verify` holds after every command;
  - undo-all restores the original bytes;
  - redo-all restores the final text.

  `citation_atoms_match_the_apps_citation_scanner` passes.
- **Property tests:** 2 of 2 pass at 512 cases (debug) and at **20,000 cases each** (release, 4.1 s). They now
  include `normalize` and skeleton `verify`.
- **Headless view tests:** 9 of 9 pass, with no window shown:
  1. `renders_paragraph_styles_at_their_own_sizes`;
  2. `caret_moves_across_blocks_of_different_sizes`;
  3. `typing_through_the_input_handler_and_enter_backspace`;
  4. `bold_toggle_on_a_selection_then_undo_redo`;
  5. `ime_composition_is_one_undo_step`;
  6. `mouse_clicks_hit_test_into_blocks`;
  7. `long_documents_lay_out_only_visible_blocks`;
  8. `real_directwrite_shaping`: Georgia; the paragraph's rows fit the 680 px column;
  9. `segmented_layout_matches_whole_line_layout`: DirectWrite, 60 rounds by default. It also passes at **400
     rounds** (`SEG_ROUNDS=400`, release, 12.9 s):
     - incremental and fresh layouts agree in every round;
     - each edit re-shapes 1 or 2 of 29-30 segments;
     - there are two f32 tie rows against gpui's whole line (§7.2).

     An earlier 400-round run failed at round 159, the row that this run reports as its first tie. The test now
     tolerates only ties (within 0.05 px of the wrap width, at most 1 per 100 rounds) and fails on any other
     difference.
- **Toolbar focus:** 1 of 1 passes. A plain `Toolbar` loses focus to a `Toggle`, and the capture-phase wrapper
  keeps it.
- **Release perf:** §13 (`perf_review_release_v5.log`, `perf_long_v5_10k.log`, `perf_release_v5.log`).

gpui 0.3 and gpui-component APIs that this design relies on. The reviewers verified them in the sources, and so did
this revision:
- `TextSystem::shape_text(SharedString, Pixels, &[TextRun], Option<Pixels>, Option<usize>)` (`text_system.rs:828`).
- `WrappedLine::{paint, paint_background, wrap_boundaries, len}`, with public `unwrapped_layout` (`line.rs:444-520`).
- `LineLayout::{x_for_index, closest_index_for_x}`.
- In `line_layout.rs`:
  - `compute_wrap_boundaries`, which is greedy over glyph x positions (line 373);
  - `layout_wrapped_line`, whose cache key holds font runs only, not colours (line 798);
  - `keep_held_layouts` (line 658).
- `EntityInputHandler` with `accepts_text_input`; `ElementInputHandler::new(bounds, entity)`;
  `window.handle_input`; `invalidate_character_coordinates`.
- `paint_underline(.., &UnderlineStyle { wavy })`, `paint_strikethrough`, `with_content_mask` and `insert_hitbox`.
- `TextSystem::add_fonts`.
- The AccessKit `Element` hooks, and `AnyView::cached`.
- Components: `Toolbar` and `ToolbarGroup` (roving focus in gpui-base), `DropdownButton`, `Toggle`, `Button`
  (prevents default on mouse down), `PopupMenu` (`menu_with_check`, `action_context`), `ContextMenuExt`, `Popover`
  (takes focus), `Tooltip`, `Kbd`, and gpui-base `Scrollbar` and `ScrollbarHandle`.
- Theme colours `caret`, `selection`, `link`, `muted_foreground` and `border` exist. Typography tokens are app-owned.

Not verified by the probe:
- pixels on a real swap chain (TestPlatform does not rasterize or present);
- the real Windows IME message flow through IMM32/TSF (the tests call the input handler directly);
- real Windows key translation for Ctrl+Shift+7/8 and Ctrl+Alt+digits, especially under AltGr layouts;
- caret blink, drag autoscroll, clipboard, find/replace, decorations, the real toolbar, the accessibility tree, the
  scrollbar handle and the sum tree (the probe walks estimates linearly);
- atom display labels (the probe still shapes U+FFFC), tables and Raw rendering, letter spacing, Source Serif 4,
  high DPI;
- the marked-text underline, which is stored but not painted.

## 19. Risks

1. **IME.**
   - gpui does not expose `ImmNotifyIME(CPS_COMPLETE)`. When the editor commits a composition on a click, Windows
     may keep its own composition window open until the next key. Mitigation: ignore platform updates that no
     longer match `marked`, and file an upstream request for a `cancel_composition` / `complete_composition`
     window API.
   - On real TSF flows, gpui may ask for ranges outside the IME block. Mitigation: `resolve` clamps them, and a
     manual matrix with Microsoft Japanese and Chinese IMEs runs before the editor ships.
2. **AltGr layouts.** On these layouts Ctrl+Alt+digit types characters (² ³ { [). The heading chords would shadow
   them. Mitigation: detect an AltGr layout and drop the Ctrl+Alt bindings there; the toolbar and palette remain.
3. **Shifted digits.** Windows may report Ctrl+Shift+7/8 as `ctrl-&`/`ctrl-*` rather than `ctrl-shift-7`/`8`.
   Mitigation: register with `KeyBinding::load` and verify on hardware.
4. **Letter spacing.** gpui `TextRun` has no letter spacing, so the Studio `letter_spacing_em` tokens cannot be
   honoured.
5. **Studio sizes.** The Studio tokens (Title 36, H1 24, H2 20, H3 17) differ from the probe's sizes (32/28/24/20).
   Typography is data, so this is a token decision, not code.
6. **Markdown normalization.** Edited hard-wrapped paragraphs become single lines, which can surprise users who
   hard-wrap. P1 re-wrap mitigates this.
7. **HTML-mark fallback.** In flanking cases files get `<em>` and `<strong>` tags. This is lossless, but visible in
   other editors. Minimal escaping makes the delimiter tiers succeed more often than before.
8. **Segmented shaping.**
   - Shaping does not cross segment boundaries (a space before a word), and bidi is resolved per segment.
   - Our wrap is a port of gpui 0.3's `compute_wrap_boundaries`, so a gpui upgrade that changes the rule must be
     ported too. The equivalence test fails if the two diverge.
   - Segment ends require a word start after spaces, so text with no spaces gets no segments: CJK runs without
     spaces fall back to whole-line shaping. P1 adds ends at ideograph boundaries, which are UAX#14 breaks without
     context.
   - Mitigation: segments are used only for hard lines over 2 KB, and the DirectWrite equivalence test is in CI.
9. **Accessibility.** AccessKit integration of a custom element is unexercised. Narrator support may need upstream
   gpui fixes.
10. **Clipboard.** gpui on Windows has no CF_HTML or RTF, so formatting is lost both ways with Word and browsers
    until the P1 Windows clipboard code lands (under the UI `unsafe` and DAG rules).
11. **Alternatives.** gpui-kit-markdown-editor 0.6 and gpui-kit-block-editor 0.1 exist, but depend on gpui-kit
    0.13 and 0.10. They are incompatible with the `=1.0.0` pin, so they are reference only (Appendix A).
12. **Window-level frame cost.** TestPlatform measures exclude D3D11 present and the rest of the Studio window.
    Mitigation: `AnyView::cached` siblings, and real-app measurement with the gpui profiler before the bench
    baselines are frozen.

## Appendix A. Alternatives considered

| Option | Verdict |
|---|---|
| Keep gpui-component `EditorState` and style Markdown via highlighting/decorations | Rejected. It has a uniform line height (no real heading sizes) and shows Markdown syntax, which is what the user called clutter. |
| gpui-kit `editor_host` seam (`collect_leaf_geometry`, `BlockNode`) | It compiles (earlier hostprobe), but it imposes its own block-tree and geometry conventions. Kept as a fallback for rendering Raw and table blocks. |
| `gpui-kit-markdown-editor` 0.6.0, `gpui-kit-block-editor` 0.1.1 (Apache-2.0) | Incompatible: they need gpui-kit 0.13 and 0.10, and our pin is `=1.0.0`. Their designs (steps, projection, input rules) were read as prior art. |
| `gpui-rich` 0.1.0-pre.3, `gpui-flowtext` 0.1.0 | Pre-release, with different gpui versions and no source-preserving Markdown. Not adopted. |
| comrak (already pinned for export) for parsing | pulldown-cmark gives source offsets on a streaming iterator, which is exactly what source-preserving save needs. comrak stays for export. |
| Tree-shaped document (ProseMirror-like) | It is more general, but positions, virtualization and undo all get harder. Flat leaves with container ids and `normalize` cover every construct we edit. |
| Long paragraphs: own wrap **and own glyph paint** over `layout_line` segments (the performance reviewer's proposal) | Adopted in part (D13): our own wrap over fixed `layout_line` segments. Painting is not ours: visible rows go through `shape_line`, so there is no port of gpui's `paint_line` (about 150 lines) and no decoration painting of our own. |
| Long paragraphs: row-aligned segments through `shape_text` | Built and measured in the probe, then rejected. The median was good, but the re-wrap cascade made the worst case equal to whole-paragraph shaping (§7.2). |
| Long paragraphs: per-hard-line shaping (the original risk 8 mitigation) | Rejected. gpui already caches per hard line, so it helps only poems and code. It does nothing for a long paragraph without hard breaks. |

## Review resolutions

Two adversarial reviews of revision 1 were received: correctness (C1-C16) and performance with gpui (P1-P12).
"Done" means the fix is in this document and in the probe, with the test named. "Design" means the fix is specified
here but not built in the probe.

### Correctness review

| # | Sev. | Finding | Resolution |
|---|---|---|---|
| C1 | high | §6.3 escaped `[` `]` everywhere, so `[@key]` was saved `\[@key\]`; `snake_case`, `AT&T` and `&#32;` edge spaces churned files | **Done.** Pandoc citation groups are atoms (§3.3, §6.1), and app inserts are converted (`citations_to_atoms`). Minimal context escaping is followed by verification tiers (§6.3, §6.4). Edge spaces are insignificant in `canonical()` and are not written. Tests: adversarial 1, `minimal_escaping_keeps_ordinary_text_readable`, `citation_atoms_match_the_apps_citation_scanner`. App-level `cite_keys` check added to G6. **Changed from the proposal:** escaping is decided by context rules plus a per-block reparse (4 tiers), not by a per-character reparse loop. That gives the same guarantee for one reparse per block instead of one per special character. |
| C2 | high | Raw and Code blocks took part in text merges | **Done.** D14: Rule and Raw are atomic (I3). Backspace or Delete next to one selects it, and a second press removes it. Code never merges with text: the caret moves, or an empty neighbour is removed (§8.3). Typing on an atomic block makes a paragraph after it. In cross-block deletes, the text joining Code becomes its Markdown source (§4). Tests: adversarial 2, `rule_and_raw_blocks_are_atomic`. |
| C3 | high | Quotes had no identity, so adjacent quotations merged | **Done.** `Container::Quote { id }` and `ListItem::id` (D3). The parser assigns one id per Start event, and inserts get fresh ids. The writer emits a prefix-free blank line between different quote ids, and `normalize` re-ids reused containers. G3 and G6 compare skeletons up to id renaming. Test: adversarial 3. |
| C4 | high | Structural edits produced documents Markdown cannot express | **Done.** I7-I9 and `normalize` run after every structural transaction, as undoable steps (§3.1). The writer computes indents from markers it actually wrote (§6.3). Inserts inherit list items (§5). `toggle_list` numbers from 1 and converts whole items. Headings are disabled on task items. Outdent and Enter on parent items have Markdown-faithful semantics (§3.2). The edit-sequence fuzz is implemented with arbitrary positions and `verify` after every command. Tests: adversarial 4, `edit_sequences.rs` (120,000 commands). |
| C5 | high | The IME marked range was bare UTF-16 offsets "in the caret block" | **Done.** `marked: (BlockId, bytes)`. Every outside selection change, command, mouse event, insert, undo and blur commits first. A composition on a Rule or Raw block first moves into a new paragraph. A cross-block selection ignores the platform range and is deleted as the first step of the composition group (§8.4). `CPS_COMPLETE` is listed in §19 as an upstream request. Tests: adversarial 5, and `ime_on_a_divider_and_over_a_cross_block_selection` for the divider and explicit-range cases. |
| C6 | high | Stale positions and Tab outside lists panicked | **Done.** `resolve()` at every API boundary: clamp, grapheme snap, atomic offset 0, and the journal for removed blocks (§4). `Anchor` + `resolve_anchor` for stored carets. `indent` and `outdent` return `bool`, and the view propagates. `debug_check` runs after every transaction in debug builds, and the fuzz treats any panic as a failure. Test: adversarial 6. |
| C7 | medium | Atoms lost their link, and multi-line atoms in quotes got a doubled prefix | **Done.** Atoms inherit the open link. Atom and Raw text is stored without container prefixes, and the writer re-adds them once. Tests: `reference_links_and_linked_images_keep_their_form`, `multi_line_atoms_and_raw_blocks_in_quotes_keep_one_prefix`. |
| C8 | medium | The per-block verify ignored link definitions, and shortcut references were rewritten | **Done.** Verification parses with the document's definitions appended (§6.4). `LinkKind::Reference { label, form: Full/Collapsed/Shortcut }` is written back in its form. A reference that lost its definition is written inline. Test: `reference_links_and_linked_images_keep_their_form`. |
| C9 | medium | The heading map was fragile: Enter or paste in the Title, front matter | **Done.** The map is detected on first open, skipping leading Raw blocks, then persisted per essay (§3.1, §12.5 contract). I5 is enforced in commands: Enter anywhere in the Title, multi-line paste, and inserts at the Title (§8.3, §5). `normalize` demotes a misplaced Title. Test: `heading_map_detection_skips_front_matter_and_respects_persisted_plain`. The persistence column is a contract change for DESIGN.md's owner. |
| C10 | medium | Locality: an edit rewrote following quotes and lists, and a Raw item made a list loose | **Done.** The writer copies clean leaves verbatim when the items they continue were opened verbatim and the items they open have a measured `pad` (§6.2). Separators use the list's `tight` flag regardless of Raw, and tightness is one value per list. **Changed from the proposal:** a measured `pad` per item replaces the proposed `opens: u8` count. The pad also tells the writer the exact source indent, which `opens` alone did not. |
| C11 | medium | The F4 block-quote format is a list nested in the quote | **Design (contract).** The new `format_insert(BlockQuote)` text has the attribution as an em-dash paragraph inside the same quote (§12.5). The editor's "attribution paragraph" rule hides the trailing citation label (§7.2). The probe corpus uses the new form. |
| C12 | medium | Position mapping through Blocks steps was lossy | **Done.** Blocks steps carry `Vec<Seg>` maps for splits, merges and identity, which are inverted on undo. A bounded journal maps anchors, decorations and find matches (§4, §9). Test: `stale_positions_are_mapped_through_the_journal`. The character-identity property test is added to §16, not yet in the probe. |
| C13 | medium | CRLF and BOM were not handled | **Done.** The BOM is stripped, CRLF is normalized, `Eol { Lf, Crlf, Mixed }` is recorded, and the output is converted back (§6.1). `crlf_and_bom_round_trip` now asserts block 0 is the Title and every edited line ending is CRLF. |
| C14 | medium | Undo grouping gaps: collapsed mark toggle, single-update composition, history limit | **Done.** A collapsed toggle sets a barrier. Compositions use group ids, are squashed by id, end with intent Other, and are dropped when net-empty (§5). Test: `cancelled_composition_leaves_no_undo_step`, plus the fuzz's IME command. |
| C15 | low | Smaller codec losses | **Done:** tilde fences for an info string with a backtick, `&` in destinations and titles, the Email kind with `mailto:`, and a sole empty paragraph in a quote or item kept as `>` or `-`. Test: `code_fences_and_link_destinations`. **Documented instead of fixed:** hard breaks at a paragraph's edges are dropped (§6.5 normalizations). Writing `<br>` would put HTML in files for an invisible effect. |
| C16 | low | G6 could not see structure failures | **Done.** `verify` compares skeletons (§6.5), and the app-level `cite_keys` and `cb://entry` checks are added to G6. |

### Performance and gpui review

| # | Sev. | Finding | Resolution |
|---|---|---|---|
| P1 | high | Each keystroke re-shapes the whole paragraph (5,000 words: 8.4 ms quiet, 19.8 ms loaded) | **Done in the probe** (D13, §7.2). Hard lines over 2 KB are shaped in fixed 1.2 KB segments with `layout_line`, and segment ends are mapped through edits so unchanged segments hit gpui's cache. Our port of gpui's wrap rule runs over the segments, and visible rows are painted through `shape_line`. Measured: the 5,000-word keystroke went from 8.6 ms to 0.8 ms median (max 1.4 ms), and the 10,000-word keystroke is 1.1 ms (max 1.9 ms) (§13). Test: `segmented_layout_matches_whole_line_layout`. **Changed from the proposal:** wrap is ours, but painting stays gpui's (per-row `shape_line`), so there is no `paint_line` port. A first variant, row-aligned segments without our own wrap, was built, measured and rejected, because re-wrap cascades left its worst case at whole-paragraph cost (§7.2). A 10,000-word case is added to the reviewer's bench, and bench-guard rows for 2,000-, 5,000- and 10,000-word paragraphs are added to §13. |
| P2 | high | The toolbar `Toggle` steals focus | **Done (verified by the reviewer's test).** The capture-phase `prevent_default` wrapper, the dropdown via `Button::dropdown_menu` + `action_context`, and focusable fields outside the wrapper (§10). The test is in the essay-toolbar acceptance. |
| P3 | medium-high | No height model: a cold jump took 60-128 ms, there was no bottom clamp, and no scrollbar | **Done in the probe; sum tree is design.** Estimated heights are used while walking (a cold jump now costs 1.6-1.8 ms, 4-9 blocks), and the bottom clamps at mid-viewport (verified). The sum tree, `ScrollbarHandle`, the per-frame shaping cap and the persisted `(ordinal, offset)` scroll move to P0 (§7.3). |
| P4 | medium | "Drop the cache on width change" discards a free optimisation; an LRU of 512 blocks is the wrong unit | **Design.** Lazy in-place invalidation on width change, drop only on zoom or font change, fonts registered before documents, a bound of 2M glyphs, and no theme epoch (§7.2). |
| P5 | medium | IME preedit drove autosave and spell-check; read-only kept the IME on; no-op undo steps | **Done in the probe:** the composing flag on the change event (`Changed { composing }` in the probe, `Edited { composing }` in §15), `accepts_text_input = !read_only`, net-empty compositions dropped, and the scroll handler invalidates character coordinates. **Design:** EssayView skips autosave, spell and related queries while composing, and `notify_text_input_changed` / `notify_text_selection_changed` after programmatic edits (§8.4). |
| P6 | medium | Popovers and menus do not fit the focus model | **Design.** The non-focusable `[[` list with the `RichText && completing` context, right-button caret placement, the caret menu via `PopupMenu::build(..).action_context(..)` in `deferred(anchored(..))` with focus restored on dismiss (§12.3, §8.1). studio-ui.md's focus-trapped `CaretPopover` is kept for the Insert picker only (§12.5 note). |
| P7 | medium | §13 numbers overstated headroom | **Done.** §13 now reports the realistic corpus, one dispatch plus one frame, quiet and loaded, and excludes present explicitly. Budget planning uses 2-4 µs per word plus about 1 ms. Sibling views are cached (§12.5), and the real app is measured with the gpui profiler. |
| P8 | medium | U+FFFC atoms cannot paint as sized chips | **Design.** Display strings with labels and a model<->display offset map (§7.2). Citation labels follow studio-ui.md §4.1. Listed as not verified in §18. |
| P9 | low-medium | `with_element_opacity` is private; `paint_background` was never called; paint walks every line | **Done in the probe:** `paint_background` is called before text (inline-code backgrounds now paint), and lines and rows outside the mask are culled. The idle frame with a 1,500-line code block went from 0.69 to 0.16 ms. **Design:** Fade is done by re-shaping with faded colours, which hits the cache (§7.4). |
| P10 | low | The snapshot claim was inconsistent | **Design.** `Vec<Arc<Block>>` with `make_mut` (§3.1, D12), plus an id->index map, a display-number cache and a selection `HashMap` (§13 plan 1). The probe still clones blocks (0.12 ms). |
| P11 | low | No rich clipboard on Windows | **Design.** Stated in §8.5 and §19. P1 CF_HTML writer and reader. |
| P12 | info | API inventory | **Done.** Cited in §18 with file and line references. |

### Rejected or narrowed

- **C1, per-character escaping loop:** narrowed to per-block tiers (see C1).
- **C10, `opens: u8`:** replaced by the measured `pad` (see C10).
- **C15, writing `<br>` for edge hard breaks:** rejected. Dropping them is a documented normalization.
- **P1, own glyph painting:** not adopted. Own wrap was adopted, and painting goes through per-row `shape_line`
  (see P1).
- **P6, rendering completion inside EssayView instead of a `CaretPopover`:** accepted, but the list keeps
  studio-ui.md's look. Only the focus trap is dropped.
