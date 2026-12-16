# Common Book UI build plan (Studio UI and the WYSIWYG editor)

**Status:** v1, 2026-12-16. This is the build contract for every UI unit. DESIGN.md v1.3 §3, §4.18, §10 and §13 point here.

**Inputs, in order of precedence for the UI:**
1. `docs/design/studio-ui.md`: screens, components, keys, states. `docs/design/studio-tokens.json` (v2) wins on every size,
   colour and typography value, including over richtext-editor.md.
2. `docs/design/richtext-editor.md` (rev 2): the editor model, codec, view, its §15 signatures and its §17 units. This
   plan re-cuts those units (§7).
3. `docs/design/studio-api-gaps.md`: gaps G1 to G28. Each one is either closed by `contract-delta-v1.3.md` in wave B or
   covered by a wave-A fallback (§5).
4. `docs/DESIGN.md` and `docs/contracts.md`: the core contract. cb-types, cb-api and FakeCore are frozen and implemented
   today.

**Binding user decisions.**
- Studio dark, exactly as the approved mockups.
- Declutter: details appear only on selection or filter; no counts and no badges. Originals are reachable only through
  ⋯ → Version history.
- A Word-like WYSIWYG editor with a toolbar, the paragraph styles Title, Heading 1–3, Normal and Quote, and page zoom.
- Essays stay Markdown. Under the TitleFirst map, Title saves as `#` and Heading 1–3 as `##`–`####`.
- Chords: `Ctrl+K` is Link, `Ctrl+P` is the search and command palette, `Ctrl+Shift+P` is commands only. Print has no chord.

**Companion:** `docs/design/contract-delta-v1.3.md` lists every core contract change the Studio UI needs. It is applied
in wave B.

## 0. Summary

- **Wave A** has 36 units. They build every UI crate in a separate staging workspace, `ui/`, against today's cb-api and
  FakeCore, without any contract change. Where a gap exists, wave A ships the fallback listed in §5. The fallback is
  usually to hide the feature or to derive it from existing calls. Wave A runs while another workflow builds the core
  crates in the root workspace.
- **Wave B** has 9 units. They run after the core build:
  - merge `ui/` into the root workspace;
  - apply contract-delta-v1.3;
  - close every gap in the UI;
  - build `app/common-book`, the only crate that wires the real core.
- **Critical path:** ui-scaffold → rt-model → rt-edit / rt-markdown → rt-view → rt-decorations →
  essay-integration → essay-providers / essay-files / essay-inspector / ui-insert → essay-tab.

## 1. Staging workspace

### 1.1 Why a separate workspace

Another workflow is implementing the non-UI crates in the root workspace now. The root `Cargo.toml` deliberately
excludes UI crates, and no root crate may depend on gpui. All UI crates therefore live in a nested Cargo workspace
rooted at `ui/`, with its own `Cargo.toml`, `[workspace]`, `[workspace.dependencies]` and `Cargo.lock`. It reaches the
core crates through path dependencies (`../crates/cb-types`, `cb-text`, `cb-api`, `cb-spell`).

**Never edit** any of these:
- the root `Cargo.toml` or the root `Cargo.lock`;
- anything under `crates/`, `tools/`, `xtask/` or `.cargo/`;
- `target\p0` .. `target\p3`.

`cb-richtext` is staged at `ui/cb-richtext`. It has no gpui, no tokio and no I/O, and it moves to `crates/cb-richtext` at
the merge (b-merge). The app binary (`app/common-book`) is not built in wave A.

### 1.2 Layout

```
ui/
  Cargo.toml              [workspace]: members, [workspace.package], [workspace.dependencies], lints, profiles
  Cargo.lock              own lockfile, settled once by ui-scaffold
  NOTICE                  attributions: adapted third-party code and bundled assets (fonts, Lucide icons, app icon)
  LICENSES/               Apache-2.0.txt (gpui 0.3.0; gpui-kit-markdown-editor 0.6.0 if ever adapted), Lucide-ISC.txt
  cb-richtext/            pure editor core: model, codec, edits, undo, find, counts (moves to crates/ at the merge)
  cb-ui-kit/              Studio foundation: theme, tokens, fonts, icons, globals, event pump, bus, keymap, components,
                          shell (sidebar, title strip, tabs, status bar, workspace), command palette
  cb-ui-richtext/         RichTextView: layout, paint, input, IME, clipboard, scrolling, decorations
  cb-ui-editor/           essay screen: EssayView, toolbar, find bar, link popover, spell, providers, inspector,
                          Insert picker, files (open, save as, export, print, recovery, snapshots)
  cb-ui-book/             Common Book: list, detail panel, full page, in-place editing, tags, folios, Version history,
                          Capture
  cb-ui-dialogue/         Dialogue: view, transcript, composer, mode picker, context panel, Keep insights
  cb-ui-settings/         Settings (all pages, model advisor) and Welcome
```

### 1.3 `ui/Cargo.toml` (written by ui-scaffold)

```toml
[workspace]
resolver = "3"
members = ["cb-richtext", "cb-ui-kit", "cb-ui-richtext", "cb-ui-editor", "cb-ui-book", "cb-ui-dialogue", "cb-ui-settings"]

[workspace.package]
version = "0.1.0"
edition = "2024"
rust-version = "1.100.1"
publish = false

[workspace.dependencies]
# core crates (path dependencies into the root workspace; read-only for every UI unit)
cb-types = { path = "../crates/cb-types" }
cb-text = { path = "../crates/cb-text" }
cb-api = { path = "../crates/cb-api" }
cb-spell = { path = "../crates/cb-spell" }
# UI crates
cb-richtext = { path = "cb-richtext" }
cb-ui-kit = { path = "cb-ui-kit" }
cb-ui-richtext = { path = "cb-ui-richtext" }
# GUI (same pins as the probe in docs/research/probes/richtext-probe)
gpui-kit = { version = "=1.0.0" }               # default features; no tree-sitter features (the essay editor is ours)
gpui = { version = "=0.3.0" }                   # dev-only: test-support
gpui_platform = { version = "=0.3.0" }          # dev-only: bench-support (headless DirectWrite text system, benches)
gpui_sum_tree = { version = "=0.3.0" }          # height sum tree (already in the gpui tree)
icu_segmenter = { version = "=2.4.0" }          # the UAX#14 breaker gpui 0.3 wraps with (already in the tree)
# shared with the root workspace (same versions as the root pins and the root Cargo.lock)
pulldown-cmark = { version = "0.13.6", default-features = false, features = ["html", "simd"] }
unicode-segmentation = "1.14"
futures = "0.3.34"
serde = { version = "1.0.230", features = ["derive"] }
serde_json = "1.0.157"
jiff = { version = "1.1.1", features = ["serde"] }
uuid = { version = "1.29", features = ["v7", "serde"] }
tracing = "0.1.45"
proptest = "1.12"

[workspace.lints.rust]
unsafe_code = "deny"
[workspace.lints.clippy]
unwrap_used = "warn"
expect_used = "warn"
dbg_macro = "deny"
[workspace.lints.cargo]
unused_dependencies = "allow"     # ui-scaffold declares every final dependency up front (lockfile settled once)

[profile.dev.package."*"]
opt-level = 2                     # gpui is unusably slow at opt-level 0
[profile.release]
lto = "thin"
codegen-units = 1
debug = "line-tables-only"
panic = "unwind"
```

Each crate's `Cargo.toml` lists its final dependencies and dev-dependencies (§2.2). Every UI crate takes these
dev-dependencies:
- `gpui-kit` with `test-support`;
- `cb-api` with `fake` and `conformance`;
- `cb-ui-kit` with `test-support`, in every crate except cb-ui-kit itself and cb-richtext.

The crates that need real text shaping also take `gpui_platform` with `bench-support`: cb-ui-kit for the fonts tests,
cb-ui-richtext for the layout tests and benches, and cb-ui-editor for the essay bench.

cb-ui-kit declares `[features] test-support = ["gpui-kit/test-support", "cb-api/fake"]`.

**Lockfile.** ui-scaffold builds the lockfile in four steps:
1. Copy the root `Cargo.lock` (read only) to `ui/Cargo.lock`, so the crates both workspaces share keep the root versions.
2. Take the gpui-kit tree versions from `docs/research/probes/richtext-probe/Cargo.lock`, which is proven to build with
   1.100.1.
3. Resolve with `cargo metadata --format-version 1`: offline first, online only for what the local registry lacks.
4. Prune with one `cargo check`.

After that, every command runs with `--locked`, and no unit changes the lockfile.

### 1.4 Rules for every unit

- **Ownership.** A unit edits only the files it owns (§3 tables, §6). ui-scaffold writes the first version of every
  file; ownership then passes to the unit named in §3. The crate `Cargo.toml` and `clippy.toml` files, every `lib.rs`,
  `cb-ui-kit/src/{tokens,bus,actions}.rs`, `cb-ui-kit/src/keymap/mod.rs`, `cb-ui-kit/src/shell/mod.rs`, each crate's
  `actions.rs` and `keymap.rs` (plus cb-ui-richtext's), `ui/NOTICE` and `ui/LICENSES/**` stay with ui-scaffold and are
  frozen.
- **No new dependencies.** ui-scaffold declares every dependency. A missing one is a contract-change request to the
  orchestrator.
- **Contracts.** ui-scaffold writes every frozen UI signature to `docs/contracts-ui.md` (one section per crate, with an
  owner column). Changing one needs all of these:
  - a contract-change request to the orchestrator;
  - an entry in that file's change log;
  - an update by the owner of every caller.

  UI units never edit `docs/contracts.md`.
- **Build commands.** Use PowerShell, never Git Bash: its `/usr/bin/link` shadows MSVC's `link.exe`. Quote every path
  (the root path contains a space). Run cargo from `C:\Users\evanp\Common Book\ui` with
  `$env:CARGO_TARGET_DIR` set to the pool the orchestrator assigns: `C:\Users\evanp\Common Book\target\u0` ..
  `target\u3`, never `target\p0` .. `p3`. Use `-j 6` and `--locked`.
- **Done means:**
  1. `cargo build --workspace --all-targets --locked -j 6` passes.
  2. `cargo clippy --workspace --all-targets --locked -j 6 -- -D warnings` passes.
  3. `cargo fmt --all --check` passes.
  4. `cargo test --workspace --locked -j 6` passes.
  5. The unit's acceptance list passes.
  6. A reviewer agent runs an adversarial pass over the diff.

  While iterating, run the tests of your own crate only.
- **Headless only.**
  - Tests use gpui's `TestAppContext` / `VisualTestContext`. Real DirectWrite shaping comes only from
    `gpui_platform::current_platform(false).text_system()` in `bench-support` builds, which shows no window.
  - Never `cargo run` an example. Never open a window on the user's screen.
  - Never run the `ollama` CLI. Nothing in wave A talks to Ollama: FakeCore only.
- **FakeCore in tests.** `cb_ui_kit::testing::fake_core()` is `cb_api::fake::start(FakeScript { latency: Duration::ZERO,
  ..sample_script() })`, so a `Pending` resolves at once.
  - FakeCore runs streamed work on its own plain thread with real time: dialogue deltas, enrichment stages, pull
    progress and scripted questions.
  - A test that needs streamed work calls `cx.executor().allow_parking()` and
    `cb_ui_kit::testing::wait_until(cx, timeout, predicate)`, a bounded real-time wait (5 s default).
- **Concurrent root work.** A path dependency in `crates/` can fail to compile for a moment while the other workflow
  edits it. Wait and retry, and never patch it. Its public API is frozen in `docs/contracts.md`.
- **Quality.**
  - Idiomatic Rust 2024.
  - No `unwrap`, `expect`, `panic!` or unchecked indexing on runtime paths. Tests may use them.
  - A one-line doc comment on every public item.
  - No `std::sync::Mutex` / `RwLock`, no blocking I/O, no `thread::sleep` in UI crates (per-crate `clippy.toml`).
  - File access goes through CoreApi or cb-spell.
  - Assets are embedded with `include_bytes!` / `include_str!`.
- **Third-party code.** `ui/NOTICE` lists every adapted file. The only planned adaptation is gpui 0.3.0
  `src/text_system/line_layout.rs` `compute_wrap_boundaries` → `cb-ui-richtext/src/segment.rs` (Apache-2.0,
  richtext-editor.md D13).
  - An adapted file starts with `// Adapted from <crate> <version> <path> (Apache-2.0). See ui/NOTICE.`
  - Reading gpui-kit-markdown-editor 0.6.0 or gpui-kit-block-editor 0.1.1 as prior art needs no notice.
  - Copying code from them first needs a NOTICE entry, which goes through the orchestrator.
  - `tests/ui_rules.rs` fails when an "Adapted from" header is not listed in `ui/NOTICE`.
- **Wave-B-proof code** (so the contract delta lands without rewriting UI code):
  - A struct literal of a cb-types type that implements `Default` ends with `..Default::default()`, or `..base` when
    built from an existing value. Today that is `Settings`, its groups, `SessionState` and `EntryQuery`.
  - `DialogueQuery`, `TabState`, `SearchHit`, `EntrySummary` and `DocMeta` have no `Default` today. Build them in one
    private helper per crate (for example `fn dialogues(text, limit) -> DialogueQuery`); tests use fixtures from
    FakeCore's `sample_script()`. That keeps b-contract-delta's compile fixes to one line per crate.
  - Matches on `SearchHitKind`, `InsertTarget`, `HeadlinePref` and `ThemeChoice` stay exhaustive, without a `_` arm.
    b-contract-delta adds the new arms with wave-A behaviour.
- **Key bindings.** Every binding is a `cb_ui_kit::keymap::KeySpec`, installed with `cb_ui_kit::keymap::install`, which
  uses `KeyBinding::load` with the platform keyboard mapper. `KeyBinding::new` is banned. Key-caps come from the bound
  action (`Kbd::binding_for_action`, menus' automatic shortcuts), never from literal strings.

### 1.5 Merge (wave B, unit b-merge)

After the core build completes:
1. `git`-less move of `ui/cb-richtext` → `crates/cb-richtext`. The other `ui/*` crates stay where they are, which is
   their final path.
2. Delete `ui/Cargo.toml` and `ui/Cargo.lock`.
3. Change the root `members` to `["crates/*", "ui/*", "app/common-book", "tools/cb-eval", "xtask"]`, and add the GUI
   pins of DESIGN.md §3.3 (v1.3) and the internal path entries.
4. Regenerate the root `Cargo.lock`, checking that every version shared with the staging lock is unchanged.
5. Move the `ui_rules.rs` checks into `cargo xtask check-dag` / `check-contracts`.
6. Fold `docs/contracts-ui.md` into `docs/contracts.md`.

## 2. Crates

### 2.1 Crate list

| Crate | Staging → final path | Purpose |
|---|---|---|
| `cb-richtext` | `ui/cb-richtext` → `crates/cb-richtext` | Pure editor core (richtext-editor.md §2, §3–§6, §15): flat block model with container paths, inline runs and atoms, positions and anchors, steps and undo, every editing command, the source-preserving Markdown codec with verify, find and replace, outline, counts. No gpui, tokio or I/O. |
| `cb-ui-kit` | `ui/cb-ui-kit` | Studio foundation and shell: install of the theme, tokens, fonts and icons; the globals, event pump, `WorkspaceBus` and exec helpers; the keymap infrastructure and the conflict test; generic components (studio-ui.md §3.2); the shell (LibrarySidebar, TitleStrip / StudioTabs / CaptionButtons, StatusSlots, the tab model and navigation of §2.5, the workspace layout, focus regions, focus mode, notices, questions); the command palette. |
| `cb-ui-richtext` | `ui/cb-ui-richtext` | The gpui view `RichTextView` (richtext-editor.md §7–§11, §14): layout with fixed segments, typography from tokens, the height sum tree, paint, hit-testing, caret, IME, clipboard, scrolling, decorations, a11y nodes, the `RichText` keymap. |
| `cb-ui-editor` | `ui/cb-ui-editor` | The Write screen (studio-ui.md §4.1, §5; richtext-editor.md §12): EssayView (load, save, autosave, journal), EssayToolbar, FindBar, LinkPopover, spell, providers (citation hover, `[[` completion, writing actions, context menu), InspectorPanel, InsertPicker, files (open, save as, export, print, rename, move, trash, recovered text, external change, read-only, snapshots), EssayTab. |
| `cb-ui-book` | `ui/cb-ui-book` | Common Book (studio-ui.md §4.2–§4.4, §6): NoteListView, BookView with the NoteDetail panel, EntryPageView, NoteEditor, TagEditor, FolioPicker, VersionHistoryDialog, CaptureDialog. |
| `cb-ui-dialogue` | `ui/cb-ui-dialogue` | Dialogue (studio-ui.md §4.7, §4.10): DialogueView, transcript streaming, Composer, ModePicker, context panel, KeepInsightsDialog (DESIGN's HarvestDialog). |
| `cb-ui-settings` | `ui/cb-ui-settings` | Settings (studio-ui.md §4.8): every page, ModelsPage and the model advisor. Welcome (§4.9). |
| `common-book` (wave B) | `app/common-book` | The binary: main() order, real core, windows, resources, single instance, quit, end-to-end tests. |

Placement of the studio-ui.md §3.2 components:
- Generic ones go in cb-ui-kit: LibrarySidebar, NavRow, TitleStrip, StudioTabs, CaptionButtons, SearchTrigger,
  PageHeader, SegmentedTabs, SegmentedRadio, RightPanel, NoteRow, CaretPopover, KeptPill, StatusSlots, PhaseStrip,
  ModelCard, StatusDot, TopFade, DelayedLoading and `relative_date`.
- Screen-specific ones go in their screen crate:
  - FormatToolbar (`cb_ui_editor::toolbar::EssayToolbar`) and FindBar go in cb-ui-editor;
  - NoteDetail, TagEditor and FolioPicker go in cb-ui-book.

  The reason is that UI crates never depend on each other.

### 2.2 Dependency DAG (an arrow means "depends on")

```
cb-richtext     -> (pulldown-cmark, unicode-segmentation)          pure; never gpui, tokio or I/O
                   dev: proptest, cb-text (word-count parity on the corpus), serde_json (vendored CommonMark JSON)
cb-ui-kit       -> cb-api, cb-types, cb-text, gpui-kit, futures, serde, serde_json, jiff, tracing
cb-ui-richtext  -> cb-richtext, cb-ui-kit, cb-types, gpui-kit, icu_segmenter, gpui_sum_tree, futures
cb-ui-editor    -> cb-ui-kit, cb-ui-richtext, cb-richtext, cb-api, cb-types, cb-text, cb-spell, gpui-kit, futures, jiff
cb-ui-book      -> cb-ui-kit, cb-api, cb-types, cb-text, gpui-kit, futures, jiff, serde_json
cb-ui-dialogue  -> cb-ui-kit, cb-api, cb-types, cb-text, gpui-kit, futures, jiff
cb-ui-settings  -> cb-ui-kit, cb-api, cb-types, gpui-kit, futures, serde_json, jiff
common-book (B) -> cb-core, cb-api, cb-settings, cb-ui-kit, cb-ui-richtext, cb-ui-editor, cb-ui-book, cb-ui-dialogue,
                   cb-ui-settings, gpui-kit, windows-sys (build-dependency: embed-resource)
```

Rules. `cb-ui-kit/tests/ui_rules.rs` checks them in wave A; `cargo xtask check-dag` / `check-contracts` checks them
after the merge.
- `cb-richtext` never depends on gpui, tokio or any `cb-*` crate in `[dependencies]`.
- UI crates depend only on `cb-api`, `cb-types`, `cb-text`, `cb-spell`, `cb-richtext`, `cb-ui-kit`, `cb-ui-richtext`
  and external crates. They never depend on `cb-core`, `cb-store`, `cb-llm`, `cb-settings` or any tokio-using crate.
  They never depend on each other, except on `cb-ui-kit` and `cb-ui-richtext`.
- `.load_document(` clears undo. It may appear in cb-ui-editor only in `src/essay/load.rs`, and in tests.
- These strings fail the build anywhere in `ui/**/src` and `ui/**/tests`:
  - `Badge::`, `diff::Diff`, `DiffState`, `faith_badge`, `status_glyph`, `stage_strip`, `.facets(`;
  - `DeleteMode::Archive`;
  - `KeyBinding::new`;
  - `.set_value(`;
  - `Theme::sync_system_appearance`.

  The scan excludes `ui_rules.rs` itself.

### 2.3 How crates talk to each other

UI crates never call each other. Everything crosses through cb-ui-kit:
- **`WorkspaceBus`** (`cb_ui_kit::bus`): `WorkspaceRequest` events. Any crate can emit one, and the crate that owns
  that kind of request subscribes to it:
  - Workspace: `DocMoved`, `Status`, `OpenPalette`, `FocusEssay` (focusing the tab).
  - cb-ui-editor: `NewDocument`, `OpenDocument`, `InsertAtCursor`, `FocusEssay` (the flash).
  - cb-ui-book: `OpenBook`, `OpenEntry`, `OpenCapture`, `ShowVersionHistory`.
  - cb-ui-dialogue: `StartDialogue`, `OpenDialogue`, `NewDialogue`.
  - cb-ui-settings: `OpenSettings`.
- **Tab registry** (`cb_ui_kit::shell`):
  - `register_tab_kind(kind, factory)` restores tabs from `session.json`.
  - `open_tab(AnyTab, ..)` lets a crate add a tab it created itself.
  - `TabView` is the trait every tab content implements.
- **Command registry** (`cb_ui_kit::palette::register_commands`): the palette's Commands group.
- **Globals:** `CoreGlobal`, `SettingsGlobal`, `PathsGlobal`, `EventHub` (every `CoreEvent`), and `ShellState`
  (sidebar, right panel, focus mode, last focused essay, inspector segment).

Each screen crate exposes `pub fn init(cx: &mut App)` in its `lib.rs`. ui-scaffold writes these complete: each one
installs the crate's keymap and calls each module's `register(cx)`. cb-ui-kit's `init(cx, core, settings, paths)` lives
in `init.rs` and is owned by ui-core. Tests call a module's `register`
directly. **A unit's tests never run code owned by a unit it does not depend on**, because stubs `todo!()`.

## 3. Module layout and owners

Paths are relative to `ui/`. A glob owns every file it matches. "scaffold" means ui-scaffold, and the file is frozen.

### 3.1 cb-richtext

| Path | Owner | Content |
|---|---|---|
| `cb-richtext/Cargo.toml`, `clippy.toml`, `src/lib.rs` | scaffold | re-exports of richtext-editor.md §15 |
| `src/model.rs`, `src/inline.rs`, `tests/model_*.rs` | rt-model | BlockId, ContainerId, BlockKind, RawKind, Container, ListItem, ListKind, Block, Document, HeadingMap, Eol; normalize (I1–I9), list runs and tightness, debug_check; Marks, Link, LinkKind, RefForm, Style, Run, Inline and its canonical form |
| `src/markdown/{mod,parse,write,escape,cite,verify,fragment}.rs`, `tests/markdown_*.rs`, `tests/roundtrip_prop.rs`, `testdata/commonmark/**`, `testdata/essays/**` | rt-markdown | codec (§6), HeadingMap detection, verify tiers, fragments, the six-essay corpus and the realistic 50k corpus generator |
| `src/{position,step,history,editor,commands}.rs`, `tests/edit_*.rs` | rt-edit | positions, anchors, steps and Seg maps, history (grouping, barriers, composition groups), Editor and every command, ActiveState |
| `src/{find,outline,count}.rs`, `tests/query_*.rs` | rt-query | find and replace engine, outline under both maps, counts, `plain_text_with_map` |
| `tests/seq_*.rs` | rt-fuzz | edit-sequence fuzz and the anchor property |

### 3.2 cb-ui-richtext

| Path | Owner | Content |
|---|---|---|
| `Cargo.toml` (declares `[[bench]] name = "editor", harness = false`), `clippy.toml`, `src/lib.rs`, `src/actions.rs`, `src/keymap.rs` | scaffold | `actions!(richtext, ..)` and the complete `RichText` bindings of richtext-editor.md §11 |
| `src/{layout,segment,typography,cache,heights,display}.rs`, `tests/layout_*.rs` | rt-layout | shaping, fixed segments and the wrap port, rows, typography, layout cache, height sum tree, atom display |
| `src/{view,element,input,mouse,scroll}.rs`, `tests/view_*.rs`, `examples/demo.rs` | rt-view | RichTextView entity and API, DocElement, EntityInputHandler and clipboard, mouse, scrolling and scrollbar, a11y nodes |
| `src/decorations.rs`, `tests/decorations_*.rs` | rt-decorations | layers, mapping through steps, paint |
| `benches/**` (incl. `benches/baseline.json`) | rt-bench | richtext-editor.md §13 rows |

### 3.3 cb-ui-kit

| Path | Owner | Content |
|---|---|---|
| `Cargo.toml`, `clippy.toml`, `src/lib.rs`, `src/tokens.rs` (complete: every studio-tokens.json v2 value as a constant), `src/bus.rs` (complete: request and navigation types), `src/actions.rs`, `src/keymap/mod.rs` (complete: `KeySpec`, the Workspace and Palette bindings, `CONTEXT_PARENTS`, `builtin_input_keys`), `src/shell/mod.rs` (module declarations and re-exports), `assets/fonts/**`, `assets/brand/**`, `tests/ui_rules.rs` | scaffold | |
| `build.rs`, `src/{theme,fonts,icons}.rs`, `assets/themes/**`, `assets/lucide/**`, `tests/{theme,fonts,icons,tokens}_*.rs` | ui-theme | theme install, high contrast, fonts, per-size icon strokes, CbAssets |
| `src/{init,globals,pump,exec,testing}.rs`, `src/keymap/{load,check,layouts}.rs`, `tests/{core,keymap}_*.rs` | ui-core | init, globals, event pump, run helpers, DelayedLoading, keymap loading and conflict checking, test support |
| `src/components/**`, `src/widgets.rs`, `src/time.rs`, `tests/{components,widgets,time}_*.rs` | ui-components | generic components, NoteRow, kind icons, snippet highlights, G9 date formatting |
| `src/shell/{sidebar,title_strip,status_bar}.rs`, `tests/chrome_*.rs` | ui-shell-chrome | LibrarySidebar, SearchTrigger use, TitleStrip / StudioTabs / CaptionButtons, StatusBar with StatusSlots |
| `src/shell/{tabs,session}.rs`, `tests/tabs_*.rs` | ui-tabs | TabKind, TabView, AnyTab, registry, tab list model, closed stack, session save and restore, close and quit prompts, DocMoved |
| `src/shell/{workspace,focus,notices,questions,empty}.rs`, `tests/workspace_*.rs`, `examples/demo.rs` | ui-workspace | Workspace view and layout, narrow-window rules, F6 regions, focus mode, notice routing and Recent messages, core questions, empty workspace, bus routing |
| `src/palette/**`, `tests/palette_*.rs` | ui-palette | PaletteView, CommandRegistry, result grouping |

### 3.4 cb-ui-editor

| Path | Owner |
|---|---|
| `Cargo.toml` (declares `[[bench]] name = "essay", harness = false`), `clippy.toml`, `src/lib.rs`, `src/actions.rs`, `src/keymap.rs` | scaffold |
| `src/toolbar/**`, `tests/toolbar_*.rs` | essay-toolbar |
| `src/find_bar/**`, `src/link_popover/**`, `tests/{find,link}_*.rs` | essay-find |
| `src/essay/**` (`mod.rs` EssayView, `load.rs`, `save.rs`, `autosave.rs`, `meta.rs`, `page.rs`, `heading_map.rs`, `goto_heading.rs`, `zoom.rs`), `benches/**`, `tests/essay_*.rs` | essay-integration |
| `src/spell/**`, `src/providers/**`, `tests/{spell,providers}_*.rs` | essay-providers |
| `src/files/**`, `tests/files_*.rs` | essay-files |
| `src/inspector/**`, `tests/inspector_*.rs` | essay-inspector |
| `src/insert/**`, `tests/insert_*.rs` | ui-insert |
| `src/tab/**` (EssayTab, factory, palette commands, action wiring), `tests/tab_*.rs`, `examples/demo.rs` | essay-tab |

### 3.5 cb-ui-book

| Path | Owner |
|---|---|
| `Cargo.toml`, `clippy.toml`, `src/lib.rs`, `src/actions.rs`, `src/keymap.rs` | scaffold |
| `src/capture/**`, `tests/capture_*.rs` | ui-capture |
| `src/list/**`, `tests/list_*.rs` | ui-book-list |
| `src/history/**`, `tests/history_*.rs` | ui-history |
| `src/book/**` (BookView composition, tab kinds Book and Entry), `src/detail/**`, `src/page/**`, `tests/{book,detail,page}_*.rs`, `examples/demo.rs` | ui-book-detail |
| `src/note_editor/**`, `src/tags/**`, `src/folios/**`, `tests/{note_editor,tags,folios}_*.rs` | ui-book-edit |

### 3.6 cb-ui-dialogue

| Path | Owner |
|---|---|
| `Cargo.toml`, `clippy.toml`, `src/lib.rs`, `src/actions.rs`, `src/keymap.rs` | scaffold |
| `src/composer/**`, `tests/composer_*.rs` | ui-composer |
| `src/keep/**`, `tests/keep_*.rs` | ui-keep-insights |
| `src/{view,transcript,header,context_panel,modes}/**`, `src/tab.rs`, `tests/dialogue_*.rs`, `examples/demo.rs` | ui-dialogue |

### 3.7 cb-ui-settings

| Path | Owner |
|---|---|
| `Cargo.toml`, `clippy.toml`, `src/lib.rs` | scaffold |
| `src/models/**`, `tests/models_*.rs` | ui-settings-models |
| `src/welcome/**`, `tests/welcome_*.rs` | ui-welcome |
| `src/{view,pages}/**`, `src/tab.rs`, `tests/settings_*.rs`, `examples/demo.rs` | ui-settings |

## 4. Frozen interfaces

ui-scaffold writes these signatures as stubs (`todo!("<owning unit id>")`; stub parameters may be `_`-prefixed) and
copies them into `docs/contracts-ui.md`.
- Data types (public structs, enums, traits, consts and `actions!` lists) are written complete. That includes their
  derives, fields, variants and the trait default methods shown.
- Only function and method bodies are stubs.
- Opaque view structs (`/* … */`) start with private placeholder fields, which the owning unit replaces.

A unit therefore never waits for another unit just to name a type. Builder methods of components follow studio-ui.md §3.1–§3.2 and are frozen by
ui-scaffold in the same file. The items below are the cross-unit surface: every type or function another unit calls.

### 4.1 cb-richtext and cb-ui-richtext

richtext-editor.md §15 applies verbatim, with three amendments:

1. **Keymap type.** `cb_ui_richtext::keymap()` returns `Vec<cb_ui_kit::keymap::KeySpec>`, not `Vec<KeyBinding>`.
   `KeyBinding::load` needs `&App` for the keyboard mapper, so bindings are declared as data and installed by
   `cb_ui_kit::keymap::install`. The same holds for every crate's `keymap()`.
2. **Typography.** `ViewOptions::typography` defaults to `Typography::studio()`, built from `cb_ui_kit::tokens::prose`.
   This is studio-tokens.json v2; it wins over richtext-editor.md §7.1 where they differ. `ViewOptions::palette`
   defaults to `Palette::studio()`, built from the token colours (caret `#A5A3FF` 2 x 21 radius 1, selection
   `#5250D859`, quote rule `#3A3B45`, links `#A5A3FF`, citation short form `#9A9AA4`, unknown key `#D9A441`).
3. **Corpus.** The realistic 50k-word corpus generator (`cb_richtext::testing::realistic_corpus(seed)`, behind
   `#[cfg(any(test, feature = "testing"))]`) is public so benches in other crates share one corpus. rt-markdown owns
   it, in `src/markdown/mod.rs` under a `testing` submodule.

### 4.2 cb-ui-kit

```rust
// ---- lib.rs (scaffold)
pub mod actions; pub mod components; pub mod fonts; pub mod icons; pub mod keymap; pub mod palette; pub mod shell;
pub mod theme; pub mod time; pub mod tokens; pub mod widgets;
#[cfg(any(test, feature = "test-support"))] pub mod testing;
mod bus; mod exec; mod globals; mod init; mod pump;
pub use bus::*; pub use exec::*; pub use globals::*; pub use init::*;

// ---- init.rs (ui-core)
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AppPaths { pub data_dir: Option<PathBuf>, pub logs_dir: Option<PathBuf>, pub config_dir: Option<PathBuf> }
/// gpui_kit::init, fonts::install, theme::install(settings.ui.ui_scale), globals, ShellState, reduce-motion preference,
/// the Workspace + Palette keymap, then the event pump. Call once, before any window.
pub fn init(cx: &mut App, core: Arc<dyn CoreApi>, settings: Arc<Settings>, paths: AppPaths);

// ---- globals.rs (ui-core)
pub struct CoreGlobal(pub Arc<dyn CoreApi>);    impl Global for CoreGlobal {}
pub struct SettingsGlobal(pub Arc<Settings>);   impl Global for SettingsGlobal {}   // replaced on SettingsChanged
pub struct PathsGlobal(pub AppPaths);           impl Global for PathsGlobal {}
pub struct EventHub;                            impl EventEmitter<CoreEvent> for EventHub {}
pub fn core(cx: &App) -> Arc<dyn CoreApi>;      // gpui global access; init() precedes every view (asserted in tests)
pub fn settings(cx: &App) -> Arc<Settings>;
pub fn paths(cx: &App) -> AppPaths;
pub fn hub(cx: &App) -> Entity<EventHub>;
pub fn bus(cx: &App) -> Entity<WorkspaceBus>;

// ---- exec.rs (ui-core)
/// Awaits a Pending on the foreground executor; `done` runs only if the view is still alive.
pub fn run<V: 'static, T: Send + 'static>(cx: &mut Context<V>, fut: Pending<T>,
    done: impl FnOnce(&mut V, Result<T, CoreError>, &mut Context<V>) + 'static) -> Task<()>;
pub fn run_in<V: 'static, T: Send + 'static>(window: &Window, cx: &mut Context<V>, fut: Pending<T>,
    done: impl FnOnce(&mut V, Result<T, CoreError>, &mut Window, &mut Context<V>) + 'static) -> Task<()>;
/// Feeds a StreamHandle into the view; dropping the Task cancels the stream.
pub fn follow_stream<V: 'static, T: Send + 'static>(cx: &mut Context<V>, stream: StreamHandle<T>,
    item: impl FnMut(&mut V, T, &mut Context<V>) + 'static) -> Task<()>;
/// Background task wrapped in cb_api::guard::guarded: a panic becomes an Info notice and None.
pub fn spawn_bg_guarded<R: Send + 'static>(cx: &App, f: impl Future<Output = R> + Send + 'static) -> Task<Option<R>>;
pub struct DelayedLoading { /* started, visible, timer task */ }
impl DelayedLoading {
    pub const DELAY: Duration = Duration::from_millis(150);
    pub fn start<V: 'static>(cx: &mut Context<V>) -> Self;    // notifies V when DELAY passes
    pub fn visible(&self) -> bool;
    pub fn finish(&mut self);
}

// ---- bus.rs (scaffold, complete)
pub struct WorkspaceBus;  impl EventEmitter<WorkspaceRequest> for WorkspaceBus {}
pub enum WorkspaceRequest {
    /// The target essay (None = the most recently focused essay tab) inserts at its stored anchor, one undo step,
    /// without taking focus, then calls record_insertion. `announce` adds "Inserted in {essay} · Show".
    InsertAtCursor { payload: InsertPayload, target: Option<DocId>, announce: bool },
    DocMoved { doc: DocId, from: PathBuf, to: PathBuf, trashed: bool },
    NewDocument,
    OpenDocument { path: PathBuf, at: Option<DocTarget> },
    FocusEssay { doc: DocId, flash_last_insert: bool },
    OpenBook(BookViewState),
    OpenEntry(EntryId),
    OpenCapture(Option<CapturePrefill>),
    ShowVersionHistory(EntryId),
    StartDialogue(StartDialogue),
    OpenDialogue(DialogueId),
    NewDialogue,
    OpenSettings { section: Option<SharedString> },
    OpenPalette { scope: PaletteScope, query: Option<String> },
    Status(StatusLine),
    Prewarm(ModelRole),
}
pub struct CapturePrefill { pub text: String, pub origin: EntryOrigin, pub kind: Option<EntryKind>,
    pub context: Option<CaptureContext>, pub tags: Vec<String> }
/// One status-bar left-slot line of studio-ui.md §8.2 (6 s), optionally with one link (Undo, Show, Retry).
pub struct StatusLine { pub message: SharedString, pub link: Option<StatusLink>, pub tone: StatusTone }
pub struct StatusLink { pub label: SharedString, pub on_click: Rc<dyn Fn(&mut Window, &mut App)> }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] pub enum StatusTone { #[default] Normal, Danger }
/// Where to scroll in an essay: the heading index in document order (None = before the first heading), the block
/// within that section and a character offset in its plain text (G10 maps cb_types::DocPosition onto it in wave B).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocTarget { pub heading: Option<u32>, pub block_in_section: u32, pub char_offset: u32 }
/// Common Book tab state; serialized as JSON into TabState.target of the singleton "book" tab.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookViewState { pub view: BookViewKind, pub filter: String, pub sort: BookSort, pub selected: Option<EntryId> }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookViewKind { #[default] All, Inbox, Quotes, Thoughts, Questions, Folio(CollectionId), Archived, Trash }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookSort { #[default] Newest, Oldest, RecentlyOpened, AToZ, BestMatch }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaletteScope { #[default] All, Commands, Essays, Dialogues }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InspectorSegment { #[default] Related, Sources, Discuss }
impl InspectorSegment { pub fn as_str(self) -> &'static str; pub fn parse(s: &str) -> Option<Self>; }
/// Shell state other crates read (ShellState is a Global; observe it with cx.observe_global).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShellState { pub sidebar_collapsed: bool, pub right_panel_visible: bool, pub focus_mode: bool,
    pub active: Option<shell::TabKind>, pub last_essay: Option<LastEssay>, pub inspector: InspectorSegment,
    pub attention_needed: bool }
#[derive(Clone, Debug, PartialEq, Eq)] pub struct LastEssay { pub doc: DocId, pub title: SharedString }
impl Global for ShellState {}

// ---- keymap (mod.rs scaffold; load.rs, check.rs, layouts.rs ui-core)
pub struct KeySpec { pub keys: &'static str, pub action: Box<dyn Action>, pub context: Option<&'static str> }
impl Clone for KeySpec;                                  // boxed_clone
pub fn workspace() -> Vec<KeySpec>;                      // contexts Workspace and Palette (studio-ui.md §9.1)
pub const CONTEXT_PARENTS: &[(&str, Option<&str>)];      // studio-ui.md §9.2, incl. RichText under Essay
pub fn builtin_input_keys() -> &'static [(&'static str, &'static str)];  // gpui-base Input/List/Popover/Command (Windows)
/// KeyBinding::load with cx's keyboard mapper; one App::bind_keys call.
pub fn install(specs: &[KeySpec], cx: &mut App) -> Result<(), KeymapError>;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum KeyboardLayout { EnUs, DeDe, FrFr }
pub struct KeyConflict { pub keystrokes: String, pub layout: KeyboardLayout, pub contexts: (String, String),
    pub actions: (String, String), pub shadows_builtin: bool }
pub fn keymap_conflicts(specs: &[KeySpec], layout: KeyboardLayout) -> Vec<KeyConflict>;
/// Chords that cannot be typed on `layout` (Ctrl+; and Ctrl+. on de-DE, Ctrl+Alt+digit on AltGr layouts).
pub fn unreachable_chords(specs: &[KeySpec], layout: KeyboardLayout) -> Vec<&'static str>;
#[derive(Clone, Debug, PartialEq, Eq)] pub struct KeymapError { pub keys: String, pub message: String }

// ---- actions.rs (scaffold, complete)
gpui_kit::actions!(common_book, [CommandPalette, CommandPaletteCommands, CaptureThought, CaptureSelection,
    FocusBookFilter, Discuss, ToggleSidebar, ToggleRightPanel, NewEssay, OpenEssay, Save, SaveAs, CloseTab,
    ReopenClosedTab, NextTab, PreviousTab, FocusNextRegion, FocusPreviousRegion, ZoomIn, ZoomOut, ZoomReset,
    ToggleFocusMode, ToggleFullScreen, OpenSettings, Quit, InboxReview /* P1: bound, no handler */,
    // palette-only (no chord)
    Print, Export, Snapshots, RevealInExplorer, Recalibrate, ResetLayout, ShowRecentMessages, MarkAllReviewed,
    NewDialogue, VersionHistory, ShowSidebar, HideSidebar, ShowInspector, HideInspector]);
gpui_kit::actions!(palette, [PaletteInsert, PaletteFilterBook]);      // context Palette: Ctrl+Enter, Ctrl+E

// ---- tokens.rs (scaffold, complete): colours as `Rgb(u32)` / `Rgba(u32)` consts with `impl From<_> for Hsla`;
// sizes as f32 logical px; text styles as `TextToken { size, line_height, weight, letter_spacing_em, italic }`;
// modules color, typography::{ui, prose}, spacing, size, radius, shadow, motion. Plus:
pub struct UiScale(pub f32);  impl Global for UiScale {}
pub fn px(v: f32, cx: &App) -> Pixels;                   // v x UiScale

// ---- theme.rs, fonts.rs, icons.rs (ui-theme)
pub mod theme {
    pub fn install(ui_scale: f32, cx: &mut App) -> Result<(), ThemeError>;  // studio-ui.md §3.4 sequence
    pub fn set_ui_scale(ui_scale: f32, cx: &mut App);
    pub struct SystemColors { pub window: Rgb, pub window_text: Rgb, pub highlight: Rgb, pub highlight_text: Rgb,
        pub hotlight: Rgb, pub gray_text: Rgb, pub btn_face: Rgb, pub btn_text: Rgb }
    pub fn apply_high_contrast(colors: Option<&SystemColors>, cx: &mut App);   // None restores Studio Dark
    pub fn prose_family(editor: &EditorSettings, cx: &App) -> SharedString;
    #[derive(Debug)] pub struct ThemeError { pub message: String }
}
pub mod fonts {
    pub const UI_SANS: &str = "Inter"; pub const PROSE_SERIF: &str = "Source Serif 4"; pub const MONO: &str = "Cascadia Mono";
    #[derive(Clone, Debug, PartialEq, Eq)] pub struct Families { pub ui: SharedString, pub prose: SharedString, pub mono: SharedString }
    pub fn install(cx: &mut App) -> Families;   // one add_fonts call; per-family fallback (Segoe UI Variable Text /
                                                // Segoe UI, Georgia, Consolas); stored in a Global
    pub fn families(cx: &App) -> Families;
    pub fn licenses() -> &'static [(&'static str, &'static str)];  // (family, OFL text) for Settings > About
}
pub mod icons {
    /// Every icon of studio-ui.md §3.3 (Lucide 1.43 names via gpui-kit-assets 1.0.0).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum StudioIcon { FileText, BookOpen, MessagesSquare, /* … */ }
    impl StudioIcon { pub const ALL: &'static [StudioIcon]; pub fn stem(self) -> &'static str; }
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] pub enum IconSize { S12, S13, S14, S15, S16, S17 }
    pub fn icon(name: StudioIcon, size: IconSize) -> Icon;    // icons/s{size}/{stem}.svg (S17 uses the 16 px file)
    pub struct CbAssets;  impl AssetSource for CbAssets {}    // Studio icons first, then gpui_kit::assets::Assets
}

// ---- time.rs (ui-components): the G9 signatures, local until cb_text::time exists (b-shell re-exports it)
pub enum DateGroup { Today, ThisWeek, Earlier }
pub fn relative_date(t: Timestamp, now: &jiff::Zoned) -> String;
pub fn relative_phrase(t: Timestamp, now: &jiff::Zoned) -> String;
pub fn short_datetime(t: Timestamp, now: &jiff::Zoned, hour12: bool) -> String;
pub fn date_group(t: Timestamp, now: &jiff::Zoned) -> DateGroup;

// ---- widgets.rs (ui-components)
pub fn kind_icon(kind: EntryKind) -> StudioIcon;   pub fn kind_name(kind: EntryKind) -> &'static str;
#[derive(IntoElement)] pub struct NoteRow { /* … */ }
impl NoteRow { pub fn new(id: impl Into<ElementId>, entry: &EntrySummary, now: &jiff::Zoned) -> Self;
    pub fn selected(self, on: bool) -> Self; pub fn show_date(self, on: bool) -> Self; }
pub fn note_accessible_name(entry: &EntrySummary, now: &jiff::Zoned) -> String;   // "{Kind}, {author}, {date}: {text}"
pub fn snippet_highlights(snippet: &str) -> (SharedString, Vec<Range<usize>>);    // U+E000/U+E001 markers
pub fn highlighted_text(snippet: &str, cx: &App) -> StyledText;

// ---- components (ui-components): NavRow, SearchTrigger, PageHeader + Crumb, SegmentedTabs, SegmentedRadio +
// SegmentTrack, RightPanel + PanelWidth { Inspector, Detail }, CaretPopover + PopoverFocus { Trap, NonFocusable },
// show_kept_pill(label, window, cx), StatusDot + DotState, TopFade, PhaseStrip, ModelCard, icon_button,
// primary_button, secondary_button, key_cap(action), studio_dialog(Dialog, DialogSize) -> Dialog, quiet_alert(&CoreError,
// retry), empty_state(title, description, action), skeleton_lines(n), skeleton_rows(n, height).

// ---- shell (tabs.rs + session.rs ui-tabs; sidebar.rs, title_strip.rs, status_bar.rs ui-shell-chrome;
//      workspace.rs, focus.rs, notices.rs, questions.rs, empty.rs ui-workspace)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TabKind { Essay, Book, Entry, Dialogue, Settings }
impl TabKind { pub const ALL: [TabKind; 5]; pub fn as_str(self) -> &'static str;   // TabState.kind strings
    pub fn parse(s: &str) -> Option<Self>; pub fn is_singleton(self) -> bool; pub fn icon(self) -> StudioIcon; }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)] pub enum TabMarker { #[default] None, Unsaved, Failed }
#[derive(Clone, Debug, PartialEq, Eq)] pub enum TabEvent { TitleChanged, MarkerChanged, StateChanged, CloseRequested }
#[derive(Clone, Debug, PartialEq, Eq)] pub enum CloseCheck { Ready, NeedsSave { title: SharedString, failed: Option<String> } }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Region { TitleStrip, Sidebar, PageHeader, Toolbar, Main, RightPanel, StatusBar }
#[derive(Clone, Debug, PartialEq)] pub struct StatusText { pub icon: Option<StudioIcon>, pub spinner: bool, pub text: SharedString }
pub trait TabView: Render + Focusable + EventEmitter<TabEvent> + Sized + 'static {
    fn kind(&self) -> TabKind;
    fn tab_title(&self, cx: &App) -> SharedString;
    /// essay: absolute path; book: BookViewState JSON; entry: EntryId; dialogue: DialogueId; settings: section.
    fn tab_state(&self, cx: &App) -> TabState;
    fn matches(&self, state: &TabState, cx: &App) -> bool;
    fn tab_marker(&self, _cx: &App) -> TabMarker { TabMarker::None }
    fn close_check(&self, _cx: &App) -> CloseCheck { CloseCheck::Ready }
    fn save_before_close(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> Task<Result<(), CoreError>> {
        Task::ready(Ok(())) }
    fn region_focus(&self, _region: Region, _cx: &App) -> Option<FocusHandle> { None }
    /// Left status slot, item 4 (screen text) of studio-ui.md §2.4.
    fn status_text(&self, _cx: &App) -> Option<StatusText> { None }
}
pub struct AnyTab { /* AnyView + EntityId + vtable closures */ }
impl AnyTab { pub fn new<V: TabView>(entity: Entity<V>) -> Self; pub fn entity_id(&self) -> EntityId;
    pub fn view(&self) -> AnyView; pub fn downcast<V: TabView>(&self) -> Option<Entity<V>>; }
pub type TabFactory = Rc<dyn Fn(&TabState, &mut Window, &mut App) -> Option<AnyTab>>;
pub fn register_tab_kind(cx: &mut App, kind: TabKind, factory: TabFactory);
pub fn open_tab(tab: AnyTab, focus: bool, window: &mut Window, cx: &mut App);        // focuses an existing match instead
pub fn open_state(state: TabState, focus: bool, window: &mut Window, cx: &mut App) -> bool;
pub fn shell_state(cx: &App) -> &ShellState;
pub fn set_inspector_segment(seg: InspectorSegment, cx: &mut App);
pub fn recent_messages(cx: &App) -> Vec<RecentMessage>;          // last 20 notices of the session (Settings > About)
pub fn pending_warnings(cx: &App) -> Vec<UserNotice>;            // Warning notices that wait (Settings > Models)
pub fn dismiss_warning(notice: &UserNotice, cx: &mut App);
pub struct RecentMessage { pub at: Timestamp, pub notice: UserNotice }
pub struct Workspace { /* … */ }  impl Render for Workspace {}  impl Focusable for Workspace {}
impl Workspace {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn restore(&mut self, session: &SessionState, window: &mut Window, cx: &mut Context<Self>);
    pub fn session(&self, cx: &App) -> SessionState;
    /// Unsaved essays -> one "Save changes to these essays?" dialog; resolves true when quitting may proceed.
    pub fn prepare_quit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Task<bool>;
}
pub struct LibrarySidebar;  pub enum SidebarEvent { /* Navigate(..), Collapse, … */ }   // Entity, emits SidebarEvent
pub struct TitleStrip;      pub enum TitleStripEvent { /* Activate(ix), Close(ix), NewMenu(..), ExpandSidebar, … */ }
pub struct StatusBar;       // Entity; set_left_screen_text, push_line(StatusLine), set_failed_save(..), set_system(..)

// ---- palette (ui-palette)
pub struct CommandSpec { pub id: &'static str, pub label: SharedString, pub icon: Option<StudioIcon>,
    pub action: Box<dyn Action>, pub keywords: &'static [&'static str], pub enabled: Option<fn(&App) -> bool> }
pub fn register_commands(cx: &mut App, commands: Vec<CommandSpec>);
pub struct PaletteView;  impl Render, Focusable
pub fn open_palette(scope: PaletteScope, query: Option<String>, window: &mut Window, cx: &mut App);

// ---- testing.rs (ui-core; feature test-support)
pub fn fake_script() -> FakeScript;                                  // sample_script() with latency ZERO
pub fn fake_core() -> Arc<dyn CoreApi>;
pub fn init_for_test(cx: &mut TestAppContext) -> Arc<dyn CoreApi>;   // gpui_kit::init + cb_ui_kit::init with FakeCore
pub fn wait_until(cx: &mut TestAppContext, timeout: Duration, pred: impl FnMut(&mut TestAppContext) -> bool) -> bool;
```

### 4.3 cb-ui-editor

```rust
pub mod actions; pub mod essay; pub mod files; pub mod find_bar; pub mod insert; pub mod inspector; pub mod link_popover;
pub mod providers; pub mod spell; pub mod tab; pub mod toolbar;
pub fn keymap() -> Vec<KeySpec>;   // Essay, FormatToolbar, FindBar, LinkPopover, CompletionPopover, InsertPicker, RecoveredText
pub fn init(cx: &mut App);         // install keymap(); tab::register; files::register; spell::register

// essay (essay-integration)
pub struct EssayView;  impl Render, Focusable, EventEmitter<EssayEvent>
#[derive(Clone, Debug)]
pub enum EssayEvent { Loaded(DocMeta), LoadFailed(CoreError), TitleChanged(SharedString), SaveStateChanged,
    CaretParagraphChanged(Option<CaretParagraph>), SelectionChanged { words: Option<u32> }, Inserted { block: BlockId } }
#[derive(Clone, Debug, PartialEq)]
pub enum SaveState { Clean, Dirty, Saving, Saved, Failed(CoreError) }
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaretParagraph { pub block: BlockId, pub text: String, pub words: u32, pub section: Option<String>,
    pub section_index: Option<u32> }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum InsertAt { StoredAnchor, Caret }
#[derive(Clone, Debug, PartialEq, Eq)] pub enum InsertError { Loading, ReadOnly(String), Rejected(String) }
impl EssayView {
    pub fn open(path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self;          // open_doc
    pub fn new_untitled(dir: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self;  // new_doc(.., "Untitled")
    pub fn doc(&self) -> Option<&DocMeta>;
    pub fn rich_text(&self) -> Option<&Entity<RichTextView>>;      // None while loading or after a load error
    pub fn title(&self, cx: &App) -> SharedString;
    pub fn save_state(&self) -> &SaveState;
    pub fn read_only_reason(&self) -> Option<&str>;
    pub fn is_markdown(&self) -> bool;
    pub fn markdown(&self, cx: &App) -> Option<String>;
    pub fn word_counts(&self, cx: &App) -> (u32, Option<u32>);    // (total, selected)
    pub fn status_text(&self, cx: &App) -> SharedString;          // "Saved · 1,284 words" / "142 of 1,284 words"
    pub fn save(&mut self, reason: SaveReason, window: &mut Window, cx: &mut Context<Self>) -> Task<Result<SavedDoc, CoreError>>;
    pub fn reload_from_disk(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>);   // load.rs only
    pub fn replace_all_as_one_step(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), InsertError>;
    pub fn insert_payload(&mut self, payload: &InsertPayload, at: InsertAt, window: &mut Window,
        cx: &mut Context<Self>) -> Result<BlockId, InsertError>;   // one undo step; then record_insertion
    pub fn caret_paragraph(&self, cx: &App) -> Option<CaretParagraph>;
    pub fn section_text(&self, cx: &App) -> Option<(Option<String>, String)>;   // (heading, section text)
    pub fn selection_seed(&self, cx: &App) -> Option<(String, usize)>;          // Seed::Selection text and start
    pub fn scroll_to_target(&mut self, target: &DocTarget, window: &mut Window, cx: &mut Context<Self>);
    pub fn zoom(&self) -> f32;
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>);              // 0.8..=2.0, per window
    pub fn flash_last_insert(&mut self, cx: &mut Context<Self>);
    pub fn set_doc_meta(&mut self, meta: DocMeta, cx: &mut Context<Self>);       // after rename / move
}

// toolbar (essay-toolbar)
pub struct EssayToolbar;  impl Render, EventEmitter<ToolbarEvent>
impl EssayToolbar { pub fn new(view: Entity<RichTextView>, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn set_find_open(&mut self, open: bool, cx: &mut Context<Self>);
    pub fn set_disabled_reason(&mut self, reason: Option<SharedString>, cx: &mut Context<Self>);
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>); }
pub enum ToolbarEvent { OpenLinkPopover, OpenInsertPicker, InsertDivider, ToggleFind, Zoom(f32) }

// find_bar, link_popover (essay-find)
pub struct FindBar;  impl Render, Focusable, EventEmitter<FindBarEvent>
impl FindBar { pub fn new(view: Entity<RichTextView>, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn open(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>);
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Self>); pub fn is_open(&self) -> bool; }
pub enum FindBarEvent { Opened, Closed }
pub struct LinkPopover;  impl Render, Focusable, EventEmitter<DismissEvent>
pub fn open_link_popover(view: &Entity<RichTextView>, window: &mut Window, cx: &mut App) -> Entity<LinkPopover>;

// spell, providers (essay-providers)
pub mod spell { pub fn register(cx: &mut App);    // SpellService global: Speller loaded on the background executor
    pub struct SpellAttachment;                     // dropping it detaches
    pub fn attach(essay: &Entity<EssayView>, cx: &mut App) -> SpellAttachment; }
pub mod providers { pub struct ProviderSet;       // citation hover, [[ completion, context menu; dropping detaches
    pub fn attach(essay: &Entity<EssayView>, window: &mut Window, cx: &mut App) -> ProviderSet;
    pub fn open_writing_actions(essay: &Entity<EssayView>, window: &mut Window, cx: &mut App); }

// inspector (essay-inspector), insert (ui-insert)
pub struct InspectorPanel;  impl Render, Focusable
impl InspectorPanel { pub fn new(essay: WeakEntity<EssayView>, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn select(&mut self, seg: InspectorSegment, window: &mut Window, cx: &mut Context<Self>);
    pub fn find_sources(&mut self, window: &mut Window, cx: &mut Context<Self>); }
pub struct InsertPicker;  impl Render, Focusable, EventEmitter<DismissEvent>
pub fn open_insert_picker(essay: &Entity<EssayView>, window: &mut Window, cx: &mut App);

// files (essay-files)
pub fn register(cx: &mut App);
pub fn open_dialog(window: &mut Window, cx: &mut App);                          // .md .markdown .txt
pub fn save_as(essay: &Entity<EssayView>, window: &mut Window, cx: &mut App);
pub fn save_utf8_copy(essay: &Entity<EssayView>, window: &mut Window, cx: &mut App);
pub fn export(essay: &Entity<EssayView>, fmt: ExportFormat, window: &mut Window, cx: &mut App);
pub fn print(essay: &Entity<EssayView>, window: &mut Window, cx: &mut App);
pub fn rename(essay: &Entity<EssayView>, window: &mut Window, cx: &mut App);
pub fn move_to(essay: &Entity<EssayView>, window: &mut Window, cx: &mut App);
pub fn reveal(essay: &Entity<EssayView>, cx: &mut App);
pub fn move_to_trash(essay: &Entity<EssayView>, window: &mut Window, cx: &mut App);
pub fn open_trash_folder(cx: &mut App);
pub fn copy_as_markdown(essay: &Entity<EssayView>, cx: &mut App);
pub fn check_external_change(essay: &Entity<EssayView>, window: &mut Window, cx: &mut App);
pub fn show_recovered_text(items: Vec<RecoveryItem>, window: &mut Window, cx: &mut App);
pub fn open_snapshots(essay: &Entity<EssayView>, window: &mut Window, cx: &mut App);
pub fn follow_title(essay: &Entity<EssayView>, window: &mut Window, cx: &mut App);   // Untitled.md follows the Title

// tab (essay-tab)
pub struct EssayTab;  impl Render, Focusable, EventEmitter<TabEvent>, TabView
impl EssayTab { pub fn new(essay: Entity<EssayView>, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn essay(&self) -> &Entity<EssayView>; }
pub fn register(cx: &mut App);   // TabKind::Essay factory, bus handlers, palette commands
```

### 4.4 cb-ui-book

```rust
pub mod actions; pub mod book; pub mod capture; pub mod detail; pub mod folios; pub mod history; pub mod list;
pub mod note_editor; pub mod page; pub mod tags;
pub fn keymap() -> Vec<KeySpec>;   // BookList, NoteEditor, TagEditor, FolioPicker, CaptureBar, VersionHistory
pub fn init(cx: &mut App);         // keymap; capture::register; history::register; book::register

pub struct CaptureDialog;   pub fn capture::register(cx: &mut App);
pub fn capture::open(prefill: Option<CapturePrefill>, window: &mut Window, cx: &mut App);
pub struct NoteListView;  impl Render, Focusable, EventEmitter<ListEvent>
impl NoteListView { pub fn new(state: BookViewState, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn view_state(&self) -> &BookViewState;
    pub fn set_view_state(&mut self, s: BookViewState, window: &mut Window, cx: &mut Context<Self>);
    pub fn selected(&self) -> Option<&EntrySummary>;
    pub fn focus_filter(&mut self, window: &mut Window, cx: &mut Context<Self>); }
pub enum ListEvent { SelectionChanged(Option<EntrySummary>), ViewChanged(BookViewState), OpenFullPage(EntryId),
    EditSelected, TagsSelected, FolioSelected }
pub struct NoteDetail;  impl Render, Focusable, EventEmitter<DetailEvent>
impl NoteDetail { pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn show(&mut self, entry: Option<EntrySummary>, view: BookViewKind, window: &mut Window, cx: &mut Context<Self>); }
pub enum DetailEvent { EditRequested(EntryId), TagsRequested(EntryId), FolioRequested(EntryId), Removed(EntryId) }
pub struct BookView;  impl TabView          pub fn book::register(cx: &mut App);   // kinds Book, Entry; bus; commands
pub struct EntryPageView;  impl TabView
pub struct NoteEditor;   pub fn note_editor::start(detail: &Entity<NoteDetail>, entry: &EntrySummary, window: &mut Window, cx: &mut App);
pub struct TagEditor;    pub fn tags::open(entry: EntryId, anchor: Bounds<Pixels>, window: &mut Window, cx: &mut App);
pub struct FolioPicker;  pub fn folios::open(entry: EntryId, anchor: Bounds<Pixels>, window: &mut Window, cx: &mut App);
pub struct VersionHistoryDialog;  pub fn history::register(cx: &mut App);
pub fn history::open(entry: EntryId, window: &mut Window, cx: &mut App);
```

### 4.5 cb-ui-dialogue

```rust
pub mod actions; pub mod composer; pub mod context_panel; pub mod header; pub mod keep; pub mod modes; pub mod tab;
pub mod transcript; pub mod view;
pub fn keymap() -> Vec<KeySpec>;   // Dialogue, Composer, Message, ModePicker, KeepInsights
pub fn init(cx: &mut App);         // keymap; tab::register; keep::register

pub struct DialogueView;  impl TabView
impl DialogueView { pub fn open(id: DialogueId, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn start(s: StartDialogue, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn with_mode_picker(window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn id(&self) -> Option<DialogueId>; }
pub struct Composer;  impl Render, Focusable, EventEmitter<ComposerEvent>
impl Composer { pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn set_moves(&mut self, moves: &[(String, String)], cx: &mut Context<Self>);
    pub fn set_streaming(&mut self, streaming: bool, cx: &mut Context<Self>);
    pub fn set_disabled_reason(&mut self, reason: Option<SharedString>, cx: &mut Context<Self>);
    pub fn restore_draft(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>); }
pub enum ComposerEvent { Submit { text: String, options: TurnOptions }, Stop, Continue, Regenerate, EditLast,
    AttentionChanged(Attention) }
pub fn modes::mode_label(m: DialogueMode) -> &'static str;      // local display names until G13
pub struct ModePicker;  impl Render, Focusable, EventEmitter<ModePicked>
pub struct KeepInsightsDialog;  pub fn keep::register(cx: &mut App);
pub fn keep::open(id: DialogueId, title: SharedString, window: &mut Window, cx: &mut App);
```

### 4.6 cb-ui-settings

```rust
pub mod models; pub mod pages; pub mod tab; pub mod view; pub mod welcome;
pub fn init(cx: &mut App);   // tab::register (TabKind::Settings, bus OpenSettings)
// lib.rs (scaffold, complete): SettingsSection and SearchRow
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettingsSection { General, Writing, CommonBook, Sources, Models, Privacy, About }
impl SettingsSection { pub fn as_str(self) -> &'static str; pub fn parse(s: &str) -> Option<Self>; }
pub struct SettingsView;  impl TabView
impl SettingsView { pub fn new(section: Option<SettingsSection>, window: &mut Window, cx: &mut Context<Self>) -> Self;
    pub fn select(&mut self, section: SettingsSection, window: &mut Window, cx: &mut Context<Self>); }
pub struct SearchRow { pub section: SettingsSection, pub title: &'static str, pub description: &'static str,
    pub keywords: &'static [&'static str] }
pub struct ModelsPage;  impl Render
impl ModelsPage { pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self; }
pub fn models::search_rows() -> Vec<SearchRow>;
pub fn models::open_advisor(window: &mut Window, cx: &mut App);
pub struct WelcomeView;  impl Render, Focusable, EventEmitter<WelcomeEvent>
impl WelcomeView { pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self; }
pub enum WelcomeEvent { Finished }
pub const CONSENT_VERSION: u32 = 1;
pub fn needs_first_run(s: &Settings) -> bool;   // !first_run_done || consent_version < CONSENT_VERSION
```

### 4.7 Actions and keymaps (ui-scaffold, complete)

| Crate | Action namespace | Contexts it binds (studio-ui.md §9.1–§9.2; richtext-editor.md §11) |
|---|---|---|
| cb-ui-kit | `common_book`, `palette` | Workspace (every Workspace row of §9.1; `Ctrl+Shift+R` bound to the inert P1 `InboxReview`); Palette (`Ctrl+Enter`, `Ctrl+E`) |
| cb-ui-richtext | `richtext` | RichText (every "Essay / RichText" row: undo/redo, marks, `Ctrl+K`, ``Ctrl+` ``, `Ctrl+Alt+0..3`, `Ctrl+Shift+.`, `Ctrl+Shift+7/8/9`, Tab / Shift+Tab, `Ctrl+F`, `Ctrl+H`, `F3`, `Shift+F3`, `Ctrl+Shift+V`, `Ctrl+Shift+M` P1 inert) and `RichText && completing` |
| cb-ui-editor | `essay` | Essay (`Ctrl+;`, `Alt+I`, `Ctrl+.`, `Shift+F10`, Menu, `Ctrl+Shift+O`; P1 inert: `Alt+F10`, `Ctrl+L`, `Alt+Up/Down`), FormatToolbar (`Esc`), FindBar, LinkPopover, CompletionPopover, InsertPicker, RecoveredText |
| cb-ui-book | `book` | BookList (single letters only here), NoteEditor, TagEditor, FolioPicker, CaptureBar, VersionHistory |
| cb-ui-dialogue | `dialogue` | Dialogue, Composer, Message, ModePicker, KeepInsights |
| cb-ui-settings | (none) | built-in controls only |

Built-in `Input`, `List`, `Command` and `Popover` bindings are never rebound. Each crate's `tests/keymap.rs` merges
`cb_ui_kit::keymap::workspace()` with its own `keymap()` (cb-ui-editor also adds `cb_ui_richtext::keymap()`). It asserts
`keymap_conflicts(.., layout)` is empty for en-US, de-DE and fr-FR, and that every entry of `unreachable_chords` has an
alternative chord or a palette and menu path. Contexts in different crates are siblings under Workspace, so these
per-crate tests cover every pair that can be active together. b-app repeats the test on the full merged set.

## 5. Gaps: the wave-A fallback and who finishes it

| Gap | Needed by | Wave A (no contract change) | Finished by |
|---|---|---|---|
| richtext §12.5 heading map | essay save | Detected on every open (cb-richtext) and kept for the session; not persisted | b-essay |
| richtext §12.5 block-quote text | Insert | Inserts whatever `format_insert` returns. FakeCore's current `> - …` attribution renders as a list inside the quote; tests assert both forms load and round-trip | b-contract-delta (core/Fake text), b-essay |
| G1 versions | Version history, detail headline | Current text = `EntrySummary.display_text`. History is built from `entry_detail` (§6 of studio-ui.md): all originals, plus Rephrase/UserEdit/Distilled refinements with status Ok or Flagged; never Gloss or Rejected; quotes and excerpts list originals only. "Current" = `HeadlinePref::Refinement(id)`, else the latest original. Restore: latest original → `set_headline(Original)`; refinement → `set_headline(Refinement(id))`. Older originals offer Copy text only | b-book |
| G2 capture context | Version history line | "Captured {short_datetime}"; adds "while writing *{title}*" when `EntryOrigin::EssaySelection { doc, .. }` resolves through `recent_docs` | b-book |
| G3 readiness | sidebar footer, Settings cards | Derived: host `External`/`Owned` + Primary installed (`model_inventory`) = ready; `NotInstalled`/`Unreachable` = not running; `Probing`/`Starting` = loading; an active `pull_model` stream in this session = downloading; a pending Warning = needs attention | b-shell, b-settings |
| G4 offers | Settings, Welcome | Sizes only once known (`ModelStatus.size`, `PullProgressView.total`); memory need omitted | b-settings |
| G5 Welcome resume | Welcome | Starts at the first step whose work is not done (library_dir set, Primary installed) | b-settings (optional `first_run_step`) |
| G7 dialogues about an essay | inspector Discuss | Composer only (a legal state in studio-ui.md §4.1) | b-essay |
| G8 notes in use | dialogue context panel | Explanation line only, no list | b-dialogue |
| G9 dates | rows, history, meta | `cb_ui_kit::time` implements the G9 signatures | b-shell (re-export `cb_text::time`) |
| G10 palette | palette | Notes and Essays from `search_everything`; Dialogues from `list_dialogues(text)` and Turn hits; no Sources group, no section line; Doc hits open at the top | b-palette |
| G12 Draft | essay meta line | Omitted ("Edited 2 minutes ago" only) | b-essay |
| G13 modes | mode menu, picker | `modes::mode_label` names without blurbs; phases from `ModeStateView`; recommended = `settings.dialogue.default_mode` | b-dialogue |
| G14 researching | Common Book status | Empty | b-book |
| G15 cite a found source | inspector Sources | Cite hidden | b-essay |
| G16 settings and session | theme, motion, zoom, session | Studio Dark always (ThemeChoice ignored); `reduce_motion: bool`: true = Reduce, false = System (Settings shows "Follow Windows" / "On"); zoom per window, default 1.0 ("Default zoom" row hidden); session in the existing fields: `library_visible = !sidebar_collapsed`, `margin_visible = right_panel_visible`, `margin_segment = inspector segment`; prose font: `theme::prose_family` returns Source Serif 4 unless `EditorSettings.font_family` names an installed family other than the legacy default "Georgia" | b-shell, b-settings |
| G19 export dialogue | dialogue ⋯ | Menu item hidden | b-dialogue |
| G20 dialogues of a note | full page | Section hidden | b-book |
| G21 archive, trash | list, detail | Archive = `patch_entry { archived }`; trash = `delete_entry(SoftDelete)`, restore = `delete_entry(Restore)`; "Deleted for good after …" omitted | b-book |
| G22 tag completion | TagEditor | No completion list | b-book |
| G23 edit text | in-place editing | `edit_original(id, text)`, then `set_headline(Original)`, then `patch_entry { reviewed: Some(true) }`; the rewrite race is documented | b-book |
| G24 waiting kinds | dialogue markers | Marker shows `reason` verbatim after 150 ms; a `send_turn` error shows the inline Alert + Retry | b-dialogue |
| G25 quiet calibration | Welcome | Welcome never calibrates; Settings shows "Not measured yet" + Measure now (`calibrate`) | b-settings |
| G26 mark all reviewed | Inbox menu, palette | Hidden | b-shell, b-book |
| G27 benchmark | model advisor | Existing `benchmark(model)` (DESIGN §4.16); results kept for the session | b-settings (persisted per model) |
| G28 privacy clears | Settings > Privacy | Rows hidden | b-settings |
| G6, G11, G17, G18 | | Covered today | — |

## 6. Units

Effort codes: S (under a day), M (1–2 days), L (3–4 days), XL (5+ days).

### 6.1 Wave A order

| Layer | Units (each depends on ui-scaffold plus the listed units) |
|---|---|
| A0 | ui-scaffold |
| A1 | rt-model; ui-theme |
| A2 | rt-markdown [rt-model]; rt-edit [rt-model]; rt-layout [rt-model, ui-theme]; ui-core [ui-theme] |
| A3 | rt-query [rt-markdown]; rt-fuzz [rt-edit, rt-markdown]; rt-view [rt-edit, rt-markdown, rt-layout, ui-core]; ui-components [ui-theme, ui-core] |
| A4 | rt-decorations [rt-view]; rt-bench [rt-view]; essay-toolbar [rt-view, ui-components]; ui-shell-chrome, ui-tabs, ui-capture, ui-book-list, ui-history, ui-composer, ui-keep-insights, ui-settings-models, ui-welcome [ui-components] |
| A5 | essay-find [rt-decorations, rt-query, ui-components]; essay-integration [rt-decorations, rt-query, ui-components]; ui-workspace [ui-shell-chrome, ui-tabs]; ui-palette [ui-tabs, ui-components]; ui-book-detail [ui-book-list, ui-history, ui-tabs]; ui-dialogue [ui-tabs, ui-composer, ui-keep-insights] |
| A6 | essay-providers, essay-files, essay-inspector, ui-insert [essay-integration]; ui-book-edit [ui-book-detail]; ui-settings [ui-workspace, ui-settings-models] |
| A7 | essay-tab [essay-toolbar, essay-find, essay-providers, essay-files, essay-inspector, ui-insert, ui-workspace] |

### 6.2 Wave A units

#### ui-scaffold: staging workspace, manifests, frozen stubs, fonts, icon, contracts (L)
- **Owns:**
  - workspace files: `ui/Cargo.toml`, `ui/Cargo.lock`, `ui/NOTICE`, `ui/LICENSES/**`;
  - in every crate: `ui/*/Cargo.toml`, `ui/*/clippy.toml`, `ui/*/src/lib.rs`, `ui/*/src/actions.rs`,
    `ui/*/src/keymap.rs`;
  - in cb-ui-kit: `src/{tokens,bus,actions}.rs`, `src/keymap/mod.rs`, `src/shell/mod.rs`, `assets/fonts/**`,
    `assets/brand/**`, `tests/ui_rules.rs`;
  - `docs/contracts-ui.md`;
  - the first version of every other module file listed in §3: stubs that pass to their owners. This includes the
    bench targets (`cb-ui-richtext/benches/editor.rs` and `cb-ui-editor/benches/essay.rs`, each `fn main() {}`) and
    each crate's `examples/demo.rs`, so that `--all-targets` builds.
- **Spec:** this plan §1–§4; richtext-editor.md §2, §15; studio-ui.md §9.1–§9.2; studio-tokens.json v2;
  docs/research/fonts/FONTS.md; docs/design/brand/README.md.
- **Acceptance:**
  1. `cargo check --workspace --all-targets --locked -j 6`, `cargo clippy --workspace --all-targets --locked -- -D
     warnings` and `cargo fmt --all --check` pass in `ui/`, on 1.100.1 MSVC, with the assigned pool.
  2. `cargo tree -p cb-richtext -e normal` shows only pulldown-cmark and unicode-segmentation, plus their own
     dependencies. There is no gpui and no tokio anywhere in it.
  3. For every package present in both `ui/Cargo.lock` and the root `Cargo.lock`, the version is identical.
  4. The stubs and contracts are complete:
     - every signature in §4 and in richtext-editor.md §15 (as amended in §4.1) exists, with a body of
       `todo!("<owner>")`;
     - `docs/contracts-ui.md` lists them per crate, with owners;
     - each `actions.rs` / `keymap.rs` is complete per §4.7;
     - `CONTEXT_PARENTS` equals studio-ui.md §9.2, including `RichText` under `Essay`;
     - `tokens.rs` holds every value of studio-tokens.json v2.
  5. `assets/fonts/` holds the bundled fonts:
     - `Inter[opsz,wght].ttf` (876,576 B), `SourceSerif4[opsz,wght].ttf` (1,209,508 B) and
       `SourceSerif4-Italic[opsz,wght].ttf` (855,432 B), fetched from the google/fonts commits pinned in FONTS.md §2;
     - the roman Cascadia Mono variable TTF from google/fonts `ofl/cascadiamono/` at a commit this unit pins (FONTS.md
       has no pin yet; the file name is verified with the GitHub contents API);
     - `OFL-Inter.txt`, `OFL-SourceSerif4.txt` and `OFL-CascadiaMono.txt`, verbatim;
     - `SOURCES.md` with the commit SHA, the raw URL and the SHA-256 of every file;
     - every downloaded file goes to a fresh empty directory first and is checked against its SHA-256 before it is
       copied in.
  6. `assets/brand/` holds byte-identical copies of `docs/design/brand/{app.ico, app-icon.svg, png/*.png}`.
  7. `ui/NOTICE` lists the gpui `compute_wrap_boundaries` adaptation, the fonts (OFL 1.1; Source Serif 4 shipped
     unmodified because of its Reserved Font Name), the Lucide icons (ISC) and the app icon. `ui/LICENSES/` holds
     Apache-2.0 (gpui-kit-markdown-editor 0.6.0's LICENSE-APACHE) and Lucide ISC (gpui-kit-assets 1.0.0's
     LICENSE-LUCIDE).
  8. `cargo test -p cb-ui-kit --test ui_rules --locked` passes. It checks the §2.2 bans, the `.load_document(` rule,
     the dependency allowlist per crate (parsed from each `Cargo.toml`) and the NOTICE coverage. Planted violations in
     a temporary copy make it fail.

#### rt-model: document model and inline content (M)
- **Owns:** `ui/cb-richtext/src/{model,inline}.rs`, `ui/cb-richtext/tests/model_*.rs`.
- **Spec:** richtext-editor.md §3 (3.1–3.3), §15 `model`/`inline`, §16 Model row.
- **Acceptance:**
  1. `normalize` repairs each orphan, stale-copy and task case.
  2. `debug_check` asserts I1–I9 and runs in every test.
  3. Inline replace and slice keep their invariants.
  4. The canonical form normalizes edge whitespace.
  5. Typing style (the marks the next typed character gets) follows §3.3.
  6. List runs, tightness and `display_number` are correct.
  7. `Document::index_of` is answered from a map that is rebuilt only by `normalize` after structural changes (the
     test counts rebuilds).
  8. `cargo tree -p cb-richtext` still contains no gpui or tokio.

#### rt-markdown: Markdown codec (L)
- **Owns:** `ui/cb-richtext/src/markdown/**`, `tests/markdown_*.rs`, `tests/roundtrip_prop.rs`,
  `testdata/commonmark/**`, `testdata/essays/**`.
- **Spec:** richtext-editor.md §6 (6.1–6.5), §3.3 atoms, D4 heading map, §16 Codec rows, §17 rt-markdown.
- **Acceptance:**
  1. The G1–G7 cases pass, including CRLF (every edited line ending is CRLF) and BOM (block 0 is the Title).
  2. HeadingMap detection works with front matter and with a persisted override, `parse_with(.., Some(map))`. Under
     TitleFirst, Title ↔ `#` and Heading 1–3 ↔ `##`–`####`; under Plain, Heading 1–3 ↔ `#`–`###`.
  3. Constructs round-trip:
     - every inline construct and HTML mark;
     - atoms, linked images and multi-line atoms in quotes;
     - citation groups, including escaped ones;
     - reference links in their three forms;
     - email autolinks, tilde fences, `&` in destinations, and the `!`+link regression.
  4. Minimal escaping holds for `snake_case`, `AT&T`, `5 < 6`, URLs and `[@key]`.
  5. The proptest passes 512 cases by default and 20,000 with `PROPTEST_CASES=20000` (run once, result in the unit
     report). Results are compared by skeleton.
  6. CommonMark 0.31 and GFM spec examples are vendored as JSON. An untouched save is byte-identical for every
     example. Dirty-all, then save, then parse gives the same skeleton, except for the documented normalizations.
  7. The six-essay corpus in `testdata/essays/` round-trips. It covers citations, front matter, tables, footnotes,
     nested lists in quotes, loose lists, CRLF+BOM and non-ASCII.
  8. The attribution paragraph `> — Seneca, *Moral Letters* 13 [@seneca-letters-13]` parses into a quote paragraph
     whose last inline is a citation atom. The legacy `> - …` form parses as a list inside the quote and still
     round-trips.
  9. `verify` covers all four tiers.
  10. Parsing the realistic 50k-word corpus (`testing::realistic_corpus`) takes at most 10 ms in release (the
      richtext-editor.md §13 budget is 20 ms).

#### rt-edit: positions, steps, history, editor commands (XL)
- **Owns:** `ui/cb-richtext/src/{position,step,history,editor,commands}.rs`, `tests/edit_*.rs`.
- **Spec:** richtext-editor.md §4, §5, §8.3, §10, §15 `position`/`step`/`history`/`editor`/`commands`, §16 Edits row.
- **Acceptance:**
  1. There is one unit test per Word rule of §8.3, including:
     - Title Enter at offset 0 and mid-title;
     - Backspace and Delete next to Raw, Rule and Code;
     - unbullet into the previous item;
     - Enter in a parent item; Shift+Tab on a parent;
     - a list toggle on a nested list;
     - Tab outside a list returning false;
     - a composition cancelled with Esc leaving no undo step;
     - a collapsed mark toggle acting as an undo barrier.
  2. Every `Command` of §10 works, and `active_state()` reports pressed, mixed and disabled states.
  3. Undo grouping works: 600 ms with an injected clock, barriers, and composition groups.
  4. `insert_blocks_at` / `insert_inline_at` / `replace_range` are one step each and leave other blocks untouched
     (same `Arc<Block>`, source span kept).
  5. Each step satisfies `apply` then `inverted().apply` = identity, maps included.
  6. `resolve` handles removed blocks, stale offsets, mid-UTF-8 offsets and atomic blocks.
  7. Anchors map through Text and Seg maps.
  8. `check_invariants` runs after every transaction in tests.

#### rt-query: find, outline, counts (M)
- **Owns:** `ui/cb-richtext/src/{find,outline,count}.rs`, `tests/query_*.rs`.
- **Spec:** richtext-editor.md §8.6, §15 `find`, Document `outline`/`word_count`/`plain_text_with_map`, §17 rt-query.
- **Acceptance:**
  1. `find_all` honours the case and whole-word options, and atoms never match.
  2. Replace and replace-all each produce one undo step.
  3. The outline is correct under TitleFirst and Plain.
  4. Word counts equal `cb_text::md::counts` (dev-dependency) on the essay corpus.
  5. `plain_text_with_map` round-trips offsets.
  6. Counts and the outline are per block and keyed by revision, so no whole-document pass runs per keystroke (a
     counter in the test proves it).

#### rt-fuzz: edit-sequence fuzz and anchor property (M)
- **Owns:** `ui/cb-richtext/tests/seq_*.rs`.
- **Spec:** richtext-editor.md §16 "Edit sequences (fuzz)".
- **Acceptance:**
  1. Random command sequences run over the six-essay corpus. The commands include:
     - caret and selection moves with unsnapped offsets;
     - typing Markdown specials, Enter, Shift+Enter, Backspace, Delete;
     - marks, styles, lists, Tab, Shift+Tab;
     - book quote and citation inserts at fresh or stale positions;
     - undo, redo, and IME commit or cancel.
  2. After every command the invariants hold and `verify` passes.
  3. Undo-all gives the original bytes, and redo-all gives the final text.
  4. A stored anchor points at the same character after each command whose map keeps it.
  5. The test runs 400 x 25 by default and 3,000 x 40 with `SEQ_ROUNDS=3000 SEQ_LEN=40` (run once; result in the
     report). Any panic fails.

#### rt-layout: shaping, segments, typography, cache, heights (L)
- **Owns:** `ui/cb-ui-richtext/src/{layout,segment,typography,cache,heights,display}.rs`, `tests/layout_*.rs`.
- **Spec:** richtext-editor.md §7.1–§7.3, D13; studio-tokens.json `typography.prose`; studio-ui.md §5.3.
- **Acceptance:**
  1. With Noop shaping, geometry is exact for rows, wraps, `x_for`, `offset_at`, and affinity at soft wraps.
  2. Segment equivalence (`segmented_layout_matches_whole_line_layout`) holds with DirectWrite (headless
     `gpui_platform` text system, fonts registered with `cb_ui_kit::fonts::install`). The test edits a 5,000-word
     paragraph at random, at 680 and 420 px, for 60 rounds (`SEG_ROUNDS`). After each edit:
     - the incremental and the fresh layouts are identical;
     - both have the rows of one whole-line `shape_text`, except f32 ties within 0.05 px of the wrap width, which are
       reported and capped at 1 per 100 rounds;
     - at most 2 segments are re-shaped.
  3. `Typography::studio()` equals the token table at 100% zoom:
     - Title 36/44 600 -0.015em; H1 24/32 600 -0.01em; H2 20/28 600 -0.008em; H3 17/30 600;
     - Normal 17/30 400; Quote 19/30 italic, with a 2 px `#3A3B45` rule and 22 px padding;
     - attribution 14.5/24 `#9A9AA4`; list indent 26; inline code Cascadia Mono 15.

     Zoom multiplies size and line height together.
  4. The layout cache hits on unchanged revision, width and zoom; is dropped on zoom or font change; and is bounded
     at 2M glyphs.
  5. The height sum tree uses estimates of 0.5 em per character.
  6. Atom display maps:
     - a citation's short form;
     - nothing for the final atom of an attribution paragraph;
     - "(source missing)" for an unknown key.
  7. CJK fallback shaping works.
  8. `segment.rs` carries the "Adapted from gpui 0.3.0 …" header.

#### rt-view: RichTextView (XL)
- **Owns:** `ui/cb-ui-richtext/src/{view,element,input,mouse,scroll}.rs`, `tests/view_*.rs`, `examples/demo.rs`.
- **Spec:** richtext-editor.md §7.4, §8 (8.1–8.5), §11, §14, §15 `cb_ui_richtext`; studio-ui.md §4.1 Page; §16 View row.
- **Acceptance:**
  1. The probe's view, adversarial-IME and toolbar-focus tests are ported and extended
     (docs/research/probes/richtext-probe/tests).
  2. IME works through `TestInput`: compose, commit, unmark, a click mid-composition, and undo once.
     `accepts_text_input` is false when read-only.
  3. Clipboard: plain text plus Markdown metadata round-trips between two views.
  4. Mouse: drag-select with autoscroll; double and triple click; right click emits the event with the position.
  5. Scrolling: the scrollbar handle, far-jump autoscroll and bottom clamp work, and virtualization counts stay within
     the §7.3 bounds.
  6. The caret is 2 x 21 `#A5A3FF` with radius 1. Blink follows `caret_blink` and stops under reduced motion.
  7. `bounds_for_position` / `position_for_point` round-trip, and a11y nodes are emitted.
  8. `keymap()` installs through `cb_ui_kit::keymap::install`. Every shifted chord (`Ctrl+Shift+7/8/9`,
     `Ctrl+Shift+.`, `Ctrl+Shift+V`) fires its action through `simulate_keystrokes`.
  9. The merged set with `cb_ui_kit::keymap::workspace()` has no conflicts on en-US, de-DE or fr-FR.
  10. Events fire as §15 specifies: `Edited { rev, composing }`, `SelectionChanged`, `CaretParagraphChanged`,
      `TypedTrigger` for `[[`, `Hover`, `LinkClicked`.

#### rt-decorations: decoration layers (M)
- **Owns:** `ui/cb-ui-richtext/src/decorations.rs`, `tests/decorations_*.rs`.
- **Spec:** richtext-editor.md §9; studio-ui.md §4.1 (spelling, search colours).
- **Acceptance:**
  1. Layers Spell, Search, SearchCurrent, Related, Critique and Focus can be set and cleared independently.
  2. Decorations map through Text steps and Seg maps.
  3. Paint geometry comes from the cached rows. Underline styles Solid, Dotted and Wavy work; spelling uses a 1 px
     dotted `#E5534B` at 70%.
  4. Search paints `#5250D840` and the current match `#5250D880`.
  5. `decoration_at` hit-tests a position.
  6. No decoration paints inside an atom's replacement range.

#### rt-bench: editor benches (M)
- **Owns:** `ui/cb-ui-richtext/benches/**` (incl. `baseline.json`).
- **Spec:** richtext-editor.md §13 (budgets and the bench-guard list).
- **Acceptance:**
  1. `cargo bench -p cb-ui-richtext --bench editor --locked` runs, in release, every bench-guard row of §13:
     - a keystroke in the 50k-word essay;
     - a keystroke at the start, middle and end of 2,000-, 5,000- and 10,000-word paragraphs;
     - Enter;
     - a paste of 1,000 blocks;
     - a page-down scroll and a cold scrollbar jump;
     - an IME round trip;
     - serialize + verify of 50k words;
     - a parse of 50k words.
  2. Each row is within its §13 budget on this PC.
  3. `baseline.json` records the medians and p99s plus the machine (CPU model, date).
  4. `--check` mode fails when any row regresses by more than 20% or exceeds its budget.

#### ui-theme: theme install, fonts, icons, tokens check (M)
- **Owns:** `ui/cb-ui-kit/build.rs`, `src/{theme,fonts,icons}.rs`, `assets/themes/**`, `assets/lucide/**`,
  `tests/{theme,fonts,icons,tokens}_*.rs`.
- **Spec:** studio-ui.md §3.3, §3.4, §11 High contrast; studio-dark.theme.json; studio-tokens.json v2; FONTS.md §4–§6.
- **Acceptance:**
  1. `assets/themes/studio-dark.json` is a verbatim copy of `docs/design/studio-dark.theme.json`.
  2. `theme::install` follows studio-ui.md §3.4:
     - parse `ThemeSet` from `include_str!`;
     - add it to `ThemeRegistry`;
     - set `dark_theme`;
     - call `Theme::change(ThemeMode::Dark, ..)`;
     - set `font_size = 16 x ui_scale`;
     - set `sheet.margin_top = 40` and `notification.margins.top = 56`.

     Tests assert the mode is Dark, `Theme::font_size == 16 x ui_scale` for 1.0, 1.125, 1.25 and 1.5, and sampled
     colours equal the JSON. No code calls `sync_system_appearance` or `apply_config` directly.
  3. `apply_high_contrast(Some(colors))` maps the §11 table on a synthetic palette. `apply_high_contrast(None)` restores
     every Studio colour.
  4. `fonts::install` makes one `add_fonts` call. On the headless DirectWrite text system, `all_font_names()` contains
     "Inter", "Source Serif 4" and "Cascadia Mono". Any extra optical-size families are listed in the unit report.
  5. Laid-out widths differ between weights 400 and 600 for Inter and Source Serif 4, and between italic and roman
     (FONTS.md §6 checks 1–2). A corrupt font slice injected through a test seam falls back to Segoe UI, Georgia and
     Consolas without panicking.
  6. `prose_family` follows §5 G16.
  7. `assets/lucide/` holds exactly the `StudioIcon::ALL` SVGs, copied from the registry's
     `gpui-kit-assets-1.0.0/assets/icons`. `circle-question-mark` and `trash` are present; `circle-help` and `trash-2`
     are not.
  8. `build.rs` writes per-size files with `stroke-width = 1.5 x 24 / size` (12 → 3.0, 13 → 2.77, 14 → 2.57,
     15 → 2.4, 16 → 2.25) and uses `rerun-if-changed`. `CbAssets` serves `icons/s{size}/{stem}.svg` and then falls back
     to `gpui_kit::assets::Assets`. A test asserts that every `StudioIcon` at every `IconSize` loads non-empty bytes
     with the expected stroke width.
  9. A test parses `docs/design/studio-tokens.json` and asserts that every constant in `tokens.rs` equals it.

#### ui-core: init, globals, event pump, exec, keymap infrastructure (L)
- **Owns:** `ui/cb-ui-kit/src/{init,globals,pump,exec,testing}.rs`, `src/keymap/{load,check,layouts}.rs`,
  `tests/{core,keymap}_*.rs`.
- **Spec:** this plan §4.2; studio-ui.md §8.1 (non-fatal panics), §9.2–§9.3, §10 reduced motion; DESIGN §4.16 (event
  semantics).
- **Acceptance:**
  1. **init order.** `init` runs `gpui_kit::init` → `fonts::install` → `theme::install` → globals → `ShellState` →
     `base::set_reduce_motion_preference` (from `reduce_motion`, mapped as §5 G16) → Workspace/Palette keymap → event
     pump. After it, `core(cx)` is the same `Arc` that was passed in.
  2. **Event pump.**
     - FakeCore events reach `EventHub` subscribers in order.
     - A burst of 100 `CoreEvent::System` events is coalesced to the last one per drain (`try_next`).
     - `SettingsChanged` replaces `SettingsGlobal` and notifies observers.
     - `CoreEvent::DocMoved { doc, from, to, trashed }` is relayed to the bus as `WorkspaceRequest::DocMoved` with the
       same fields.
     - A `guard::report_nonfatal` summary becomes an Info `CoreEvent::Notice`, "Something went wrong in {area}. Your
       work is safe.".
  3. **exec helpers.**
     - `run` / `run_in` deliver to a live view and skip a dropped one.
     - Dropping `follow_stream`'s Task runs the stream's cancel closure.
     - A panicking `spawn_bg_guarded` future yields `None` plus an Info notice, and the app keeps running.
     - `DelayedLoading` is not visible at 149 ms and is visible at 150 ms (test clock); `finish()` before the delay
       means it is never visible.
  4. **keymap::install** uses `KeyBinding::load` with the platform keyboard mapper. Every shifted Workspace chord fires
     through `simulate_keystrokes`: `Ctrl+Shift+P`, `Ctrl+Shift+J`, `Ctrl+Shift+\`, `Ctrl+Shift+T`, `Ctrl+Shift+S`,
     `Ctrl+Shift+Enter`, `Ctrl+Shift+Tab`.
  5. **keymap_conflicts** behaves on synthetic sets:
     - it detects two meanings in nested contexts;
     - it reports nothing across sibling contexts;
     - it detects shadowing of `builtin_input_keys` in Input-bearing contexts;
     - it treats contexts whose parent is None as isolated.
  6. **Layouts.** The en-US, de-DE and fr-FR layout tables are present. `unreachable_chords` reports `Ctrl+;` and
     `Ctrl+.` on de-DE, and `Ctrl+Alt+digit` on AltGr layouts. The Workspace/Palette keymap has zero conflicts on all
     three layouts.
  7. **testing module.** `fake_core`, `init_for_test` and `wait_until` work from another crate's tests through the
     `test-support` feature.

#### ui-components: generic Studio components, widgets, dates (L)
- **Owns:** `ui/cb-ui-kit/src/components/**`, `src/widgets.rs`, `src/time.rs`, `tests/{components,widgets,time}_*.rs`.
- **Spec:** studio-ui.md §3.1, §3.2, §7, §8, §10, §11 roles; studio-tokens.json sizes; studio-api-gaps.md G9.
- **Acceptance:** Each component renders in `VisualTestContext` with the token sizes, asserted from layout bounds.
  1. **NavRow**: 30 px destination rows and 28 px sub-rows at indent 36. Destinations have `Role::TreeItem` with
     expanded state; sub-rows have `Role::Link`; the current item is marked current.
  2. **SegmentedTabs**: 28 px, `Role::TabList`.
  3. **SegmentedRadio**: `Role::RadioGroup`; arrow keys move the selection; the Default and Insert tracks have their
     own colours.
  4. **PageHeader**: 44 px. The breadcrumb has `Role::Navigation` "Breadcrumb", parent links are `#9A9AA4`, the
     current crumb is weight 500, and chevrons are aria-hidden.
  5. **RightPanel**: 320 and 360 px. Show and hide animate over 280 ms, or snap under reduced motion.
  6. **CaretPopover**: clamped to the window, flips above when there is no room below, never moves siblings, and
     comes in a Trap or a NonFocusable variant.
  7. **show_kept_pill**: 40 px, shown 400 ms then faded over 120 ms (no fade under reduced motion), announcing "Kept".
  8. **Small parts:**
     - StatusDot: 6 px, aria-hidden, its colours per state;
     - TopFade: 24 px;
     - PhaseStrip: one `Role::Group` named "Phase 2 of 4, Counterexamples";
     - ModelCard: collapsed and expanded, with a disclosure button;
     - SearchTrigger: its key-cap from `Kbd::binding_for_action(&CommandPalette)`.
  9. **Buttons:** icon buttons are 26/28/30 px with an `accessibility_label`, and every disabled button stays
     focusable with its reason (`A11yDisabledExt`). `studio_dialog` sets the surface `#17181C`, radius 12 and 13 px
     content text.
  10. **NoteRow:** 44 px, one line. Quotes are serif italic with "— Author". The relative date has tabular figures.
      Selected rows get fill `#1D1D31` and the 3 x 16 indicator. The accessible name is
      "Quote, Seneca, yesterday: …".
  11. **Dates:** `time` tables use a fixed `now` in Europe/Berlin and America/New_York, across a DST change. They cover
      "now", "5m ago", "3h ago", "Yesterday", a weekday ("Sun"), "Dec 10", "Dec 10, 2025", ISO weeks in `date_group`,
      and 12/24-hour `short_datetime`.
  12. **Snippets:** `snippet_highlights` maps the U+E000/U+E001 markers to byte ranges on char boundaries.
      `highlighted_text` uses `StyledText::with_highlights`.

#### ui-shell-chrome: sidebar, title strip, status bar (L)
- **Owns:** `ui/cb-ui-kit/src/shell/{sidebar,title_strip,status_bar}.rs`, `tests/chrome_*.rs`.
- **Spec:** studio-ui.md §2.1–§2.4, §8.1–§8.2, §11 roles; G3, G6 (wave-A rules in §5).
- **Acceptance:**
  1. **LibrarySidebar size.** 240 px wide. It collapses to 0 over 200 ms, instantly under reduced motion. It has
     `Role::Navigation` "Library".
  2. **Header.** The workspace menu holds Open essays folder (`library_dir`), Reveal data folder (`paths().data_dir`;
     hidden when None), Settings and Quit.
  3. **Destinations.** Essays, Common Book and Dialogues, with no counts. Only the current destination expands.
  4. **Essays sub-rows.** `recent_docs(3)`. A missing file (`exists == false`) is dimmed, and clicking it opens the
     popover with "Remove from list" (`forget_recent`). "All essays…" shows on hover or while focus is inside the
     group.
  5. **Common Book sub-rows.**
     - The views, with Folios listing manual collections only and showing "No folios yet" when empty.
     - The folio context menu has Rename in place and Delete folio… (alert, then `remove_collection`).
     - The Inbox dot shows when `query_entries { inbox: true, limit: 1 }.total > 0`, re-queried 500 ms after
       Entry events.
  6. **Dialogues sub-rows.** `list_dialogues { limit: 4 }`.
  7. **Footer.** The model button shows the dot and state text per §5 G3 and goes to Settings > Models. It shows
     "needs attention" while `ShellState.attention_needed` is set. The gear shows pressed while Settings is active.
  8. **TitleStrip.**
     - 40 px tall; every empty part is the Drag area, and at least 48 px of drag strip is always kept.
     - StudioTabs: 28 px, max 200 px, active style, the close button shown on hover or focus, and the 6 px dot for
       Unsaved or Failed (`#E5534B` when Failed).
     - The new-tab menu holds New essay, New dialogue… and Open essay…. The overflow chevron lists every tab.
     - CaptionButtons are `window_control_area` Min/Max/Close, named "Minimize", "Maximize"/"Restore" and "Close".
     - The expand-sidebar button shows only while the sidebar is collapsed.
  9. **StatusBar and StatusSlots.** 28 px.
     - Left slot priority: failed save > 6 s line > editing hint > screen text.
     - Right slot priority: AI down > starting (after 150 ms) > Offline > single-model > background held > Info for
       8 s.
     - Each slot is a polite live region. Lines expire on the test clock, and Undo / Show / Retry links invoke their
       callbacks.

#### ui-tabs: tab model, registry, session, prompts (L)
- **Owns:** `ui/cb-ui-kit/src/shell/{tabs,session}.rs`, `tests/tabs_*.rs`.
- **Spec:** studio-ui.md §2.5; this plan §4.2 shell; G16 (wave-A session mapping).
- **Acceptance:** Tests use fake `TabView` kinds.
  1. `TabKind` strings round-trip. Book and Settings are singletons. `open_state` / `open_tab` focus an existing match
     (`matches`).
  2. `Ctrl+W` closes a tab. `Ctrl+Shift+T` reopens from a stack 20 deep (`SessionState::MAX_CLOSED`).
     `Ctrl+Tab` / `Ctrl+Shift+Tab` wrap around.
  3. `ShellState.last_essay` and `ShellState.active` follow focus.
  4. `session()` / `restore()` use the existing `SessionState` fields as §5 G16 says. `restore` skips unknown kinds and
     kinds with no factory. `BookViewState` JSON round-trips in `TabState.target`.
  5. Closing a tab whose `close_check()` is `NeedsSave` shows "Save changes to {title}?" with Save / Don't save /
     Cancel, each choice tested. A failed save shows its reason under the title.
  6. `prepare_quit` lists every such tab in one dialog, "Save changes to these essays?" with Save all / Don't save /
     Cancel.
  7. `DocMoved { trashed: true }` closes the essay tab and pushes "Moved to trash · Undo". Undo runs `move_path` back
     and reopens the tab (FakeCore). A plain move updates the title in place.

#### ui-workspace: workspace view, layout, focus, notices, questions (L)
- **Owns:** `ui/cb-ui-kit/src/shell/{workspace,focus,notices,questions,empty}.rs`, `tests/workspace_*.rs`,
  `examples/demo.rs`.
- **Spec:** studio-ui.md §2 (layout, narrow windows, focus mode), §2.5 empty workspace, §8.1, §9.1 F6, §9.3 Esc,
  §4.11 Questions; richtext-editor.md §12.5 (sibling views cached).
- **Acceptance:**
  1. **Layout.** Sidebar 240 | title strip 40 | content panel (radius 10, 1 px `#1F2026`, margin-right 8) | status bar
     28.
  2. **Cached siblings.** The sidebar, status bar and right-panel host are wrapped in `AnyView::cached`. A render
     counter shows that typing in a fake editor tab does not re-render the sidebar.
  3. **Empty workspace.** It shows "Nothing open" with three buttons and their key-caps.
  4. **Toggles.** `Ctrl+\` and `Ctrl+Shift+\` toggle the sidebar and right panel and update `ShellState`.
  5. **Narrow windows.** Below 1024 px the sidebar collapses. When the main area would be narrower than 560 px the
     right panel hides, and it returns on widening unless the user hid it.
  6. **Regions.** `F6` / `Shift+F6` cycle the visible regions in the §9.1 order, using `TabView::region_focus`.
  7. **Focus mode.** `Ctrl+Shift+Enter` fades the chrome (180 ms, instant under reduced motion). Esc leaves only when
     nothing inside consumed it. `F11` toggles full screen.
  8. **Notice routing (§8.1).**
     - Success is dropped.
     - Info goes to the right status slot for 8 s and into Recent messages, a ring of 20.
     - A Warning with an action goes to `pending_warnings` and sets `attention_needed`.
     - An Error goes to a Notification that stays until dismissed.
  9. **Core questions.** `CoreEvent::Question` opens an alert with its choices, plus "Remember my answer" when
     `offer_remember` is set. Answering calls `answer_question`.
  10. **Bus routing.** `DocMoved`, `Status`, `OpenPalette` and `FocusEssay` are handled. Other requests reach the
      crate-level subscribers; a test subscriber checks this.

#### ui-palette: command palette (M)
- **Owns:** `ui/cb-ui-kit/src/palette/**`, `tests/palette_*.rs`.
- **Spec:** studio-ui.md §4.5, §9.1 Palette; G10 (wave-A rule), G17.
- **Acceptance:**
  1. **Opening.** `Ctrl+P` opens the palette (640 px, 108 px from the top) with focus in the query. `Ctrl+Shift+P`
     scopes it to Commands.
  2. **Empty query.** Recent shows `recent_docs(5)`, entries sorted Stale/Desc with limit 5, and `list_dialogues`
     with limit 5. Commands shows Capture a thought, New essay, Start a dialogue and Settings.
  3. **Typing.** `search_everything(q, 20)` runs debounced 80 ms. Groups are Notes, Essays and Dialogues (title hits
     from `list_dialogues { text }` plus Turn hits), plus Commands. A group shows only with results, at most 3 rows
     while typing and 5 for Commands. Matches are highlighted `#C9C8FF` 500. The previous results stay until new ones
     arrive, and a spinner shows only after 150 ms.
  4. **No results.** "Nothing matches "q"." plus the three "… on "q"" commands. A search error leaves only local
     commands.
  5. **Commands.** They come from `register_commands`, with key-caps from their bindings.
  6. **Palette keys.** `Ctrl+Enter` formats the highlighted note in the kind's default format and emits
     `InsertAtCursor { announce: true }`. The footer hint names the target essay. `Ctrl+E` opens Common Book filtered
     by the query.
  7. **Disabled commands** stay focusable with their reason.

#### essay-toolbar: formatting toolbar (M)
- **Owns:** `ui/cb-ui-editor/src/toolbar/**`, `tests/toolbar_*.rs`.
- **Spec:** studio-ui.md §5.1–§5.2; richtext-editor.md D11, §10; §17 essay-toolbar.
- **Acceptance:**
  1. **Layout.** The controls appear in the §5.1 order, each 30 x 30 with an explicit size. Separators are 1 x 18
     `#26272D`. The bar has `Role::Toolbar` "Formatting", with named groups.
  2. **Paragraph style button.** 124 x 30. Its label follows `active_state()` ("Mixed" over a mixed selection). The
     menu rows preview each style, with chords from the bindings.
  3. **Toggles.** Pressed toggles are `#25253F` with icon `#C9C8FF`. Undo and Redo are disabled when there is nothing
     to undo or redo.
  4. **Menus.** The Insert menu shows the P0 items only (Quote from Common Book…, Divider). The Zoom menu offers
     80–200% plus in, out and reset, and the label is the current zoom in tabular figures.
  5. **Find button** shows pressed while the bar is open.
  6. **Disabled state.** While read-only or loading, every control except Zoom and Find is disabled but focusable,
     with the reason.
  7. **Focus.**
     - A capture-phase `prevent_default` wrapper keeps focus in the editor.
     - A headless click on every control asserts the model change and that focus stays in the editor
       (`toolbar_focus.rs`).
     - Controls are not tab stops while the page is focused.
     - F6 reaches the first control, Left/Right move between controls, and Esc returns to the caret.

#### essay-find: find bar and link popover (M)
- **Owns:** `ui/cb-ui-editor/src/find_bar/**`, `src/link_popover/**`, `tests/{find,link}_*.rs`.
- **Spec:** studio-ui.md §4.1 Find bar and Link popover, §9.1 FindBar/LinkPopover, §11 roles; richtext-editor.md §8.6.
- **Acceptance:**
  1. **Find bar layout.** 36 px, `Role::Search` "Find in essay". It holds:
     - a 240 px field;
     - "3 of 12" in tabular figures as a polite live region, or "No matches";
     - Previous and Next;
     - Aa and ab| toggles;
     - Close.
  2. **Replace row.** `Ctrl+H` adds it with Replace and Replace all. Replace all is one undo step.
  3. **Keys.** Enter / Shift+Enter, Alt+C, Alt+W and Ctrl+Alt+Enter work. Esc closes and returns to the caret.
  4. **Matches** paint through the Search decorations and never inside atoms.
  5. **Link popover.** 360 px. It has an Address field and a Text to show field (when there is no selection). An
     existing link adds Remove link and Open. Enter applies `SetLink`; Esc closes and restores the caret. `cb://entry/`
     links are accepted.

#### essay-integration: EssayView (XL)
- **Owns:** `ui/cb-ui-editor/src/essay/**`, `ui/cb-ui-editor/benches/**`, `tests/essay_*.rs`.
- **Spec:** richtext-editor.md §12.1–§12.2, §12.4, §13; studio-ui.md §4.1 (page, states, attention, keys), §2.4 Write
  screen text; DESIGN §4.16 save and journal rules.
- **Acceptance:**
  1. **States.** Loading shows nothing for 150 ms, then 6 skeleton lines. A load error shows an Alert with Retry and
     Open another.
  2. **Page.** 640 px prose column with 48 px padding, shrinking to 24 on narrow windows. Placeholders are "Title" and
     "Start writing". The meta line is "Edited {relative_phrase}", with no Draft (§5 G12).
  3. **Autosave.**
     - It runs after `autosave_idle_ms`, with a ceiling of `autosave_max_ms`.
     - The snapshot takes at most 1 ms on the main thread. Serialize and verify run in the background.
     - It never saves while composing.
     - Each revision calls `RecoveryRegistry::update`; each save calls `saved`.
     - A failure sets `TabMarker::Failed` and status item 1 with Retry.
     - `Ctrl+S` saves explicitly.
  4. **Heading map.** Detected on open and used for saves in the session (§5).
  5. **Inserts.** `insert_payload` at the stored anchor is one undo step, does not take focus, and is followed by
     `record_insertion`. A read-only or loading essay returns `InsertError` with the reason.
  6. **Restore paths.** `replace_all_as_one_step` restores with one undo. `.load_document(` appears only in `load.rs`.
  7. **Zoom.** Per window, 80–200%, with `Ctrl+=` / `Ctrl+-` / `Ctrl+0`.
  8. **Go to heading.** `Ctrl+Shift+O` lists the outline, and `scroll_to_target` lands on the heading.
  9. **Attention.** `set_attention(Writing)` is debounced 2 s, and `Idle` follows 60 s of quiet.
  10. **Discuss.** `Ctrl+D` / `Discuss` starts `StartDialogue { seed: Seed::Selection }` in the default mode through the
      bus, after `prewarm(Primary)`.
  11. **Status text.** "Saved · 1,284 words", or "142 of 1,284 words" with a selection.
  12. **File kinds.** A read-only `OpenedDoc` shows the quiet bar, and the toolbar is disabled with the reason. A
      `.txt` file opens as plain paragraphs and saves without Markdown escaping.
  13. **Bench.** `benches/essay.rs` measures keystroke to frame in EssayView, with spell decorations present, on the
      realistic corpus in release. p99 is at most 4 ms.

#### essay-providers: spell, hover, `[[` completion, menus (L)
- **Owns:** `ui/cb-ui-editor/src/spell/**`, `src/providers/**`, `tests/{spell,providers}_*.rs`.
- **Spec:** richtext-editor.md §12.3; studio-ui.md §4.1 (citations, `[[`, writing actions); DESIGN §4.15 cb-spell.
- **Acceptance:**
  1. **Spell loading.** `Speller::load_bundled` / `load_paths` load from `spell_config()` on the background executor.
  2. **Spell checking.** Checks are per block, keyed by revision, and become Dotted Spell decorations. Code, URLs,
     `[@keys]` and `#tags` are skipped.
  3. **Spelling menu.** The context menu offers up to 5 suggestions, then Add to dictionary (`learn`), then the
     default items.
  4. **Citation hover.**
     - The tooltip comes from `resolve_cite_key`, with the key only there, in 12 px mono.
     - Atom labels use the short form in the user's cite style; the final atom of an attribution paints nothing; an
       unknown key paints "(source missing)" in `#D9A441` (`set_atom_labels`).
  5. **`[[` completion.**
     - Typing `[[` opens a non-focusable CaretPopover, 420 px, with at most 6 notes from `complete_titles`.
     - Enter inserts `format_insert(Link)` as one undo step, then `record_insertion`.
     - Esc leaves the typed text.
     - With no match it shows "No notes match "…"."
     - Typing keeps the focus in the document.
  6. **Writing actions.** `Ctrl+.` / `Shift+F10` / Menu opens the menu at the caret:
     - Save to Common Book: the bus `OpenCapture` with an excerpt prefill and context.
     - Discuss.
     - Find sources: selects the inspector Sources segment.

#### essay-files: files, recovery, snapshots (L)
- **Owns:** `ui/cb-ui-editor/src/files/**`, `tests/files_*.rs`.
- **Spec:** studio-ui.md §2.5 (new essay naming, trash), §4.1 (header menus, external change, read-only), §4.11
  (Recovered text, Snapshots), §8.2; DESIGN §4.16 file calls.
- **Acceptance:** All run against FakeCore.
  1. **Open.** Open… filters `.md`, `.markdown` and `.txt` and emits `OpenDocument`.
  2. **Save As and export.** Save As uses `prompt_for_new_path` + `save_doc_as`, keeping the DocId. "Save a UTF-8
     copy" works for read-only files. Export writes Markdown, Word and HTML through `export_doc`. Print calls
     `print_doc`, then `open_url` on the result.
  3. **Rename and move.** Rename… and Move to… emit `DocMoved`, and the title updates in place. Reveal in Explorer
     works.
  4. **Trash.** Move to trash calls `trash_path`, and the resulting `DocMoved { trashed: true }` reaches the bus.
     ui-tabs closes the tab and offers Undo, so this unit's test asserts only the call and the bus request. Open trash
     folder works.
  5. **Title follows.** `Untitled.md` is renamed to follow the Title on each save until the user renames it (the
     DocId is kept).
  6. **External change.** An alert "{file} changed on disk." offers Reload (`reload_from_disk`) or Keep mine.
  7. **Recovered text.** One 560 px dialog for every recovered document, with a per-row Restore/Discard
     `SegmentedRadio` and Discard all / Apply.
     - Restore opens the essay and applies the text as one undo step after the saved text (`resolve_recovery`).
     - The RecoveredText keys work.
  8. **Snapshots.** A right-side sheet lists times only. Selecting one previews it read-only with "1,240 words · Today
     10:42", and Restore is one undo step. There is no diff.

#### essay-inspector: inspector Related / Sources / Discuss (M)
- **Owns:** `ui/cb-ui-editor/src/inspector/**`, `tests/inspector_*.rs`.
- **Spec:** studio-ui.md §4.1 Inspector and states, §7 rules 2–3; G7, G15 (wave-A rules).
- **Acceptance:**
  1. **Frame.** 320 px with a 44 px header holding SegmentedTabs Related | Sources | Discuss (`Role::TabList`
     "Inspector") and Hide inspector. The segment persists in `ShellState`.
  2. **Related, the query.** It calls `suggest_for_passage(Some(doc), paragraph)` after a 1.2 s caret dwell on a
     paragraph of 12+ words.
  3. **Related, the rows.**
     - The label reads "Related to *{section}*", or "*this passage*" without headings.
     - At most 4 NoteRow-style rows show.
     - Insert and Discuss chips appear only on hover or focus. Insert goes into this essay at its stored anchor, with
       no status line.
     - The empty text is "Related notes appear here as you write."
  4. **Sources.** "Find sources for this section" calls `find_sources_for_text(section)` through `follow_stream`. Rows
     append in arrival order. Open and Not relevant work; Not relevant hides the row for the section. Cite stays
     hidden. The offline, error and none states use the §4.1 copy.
  5. **Discuss.** The composer "Ask about this section…" starts a `Seed::Selection` dialogue through the bus. A 300 ms
     hover or focus sends `prewarm(Primary)`. With local AI down, the composer is disabled but focusable, with Start.

#### ui-insert: Insert from Common Book (M)
- **Owns:** `ui/cb-ui-editor/src/insert/**`, `tests/insert_*.rs`.
- **Spec:** studio-ui.md §4.6, §9.1 InsertPicker; DESIGN F4 formats; G11 (covered).
- **Acceptance:**
  1. **Popover.** A 664 px CaretPopover, 8 px below the caret line, flipping above when needed. The page, inspector
     and caret never move.
  2. **Search field.** The Input keeps focus. `capture_action` MoveUp/MoveDown move the highlight.
  3. **Empty field.** The list renders when related results resolve or after 300 ms. Related rows come first, then
     recent ones, and late results never shift the visible rows.
  4. **Preview.** The highlighted option expands to a preview with "Inserts word for word · Sourced on {host}", and
     the misattribution line in `#D9A441` when needed.
  5. **Insert as.** A `SegmentedRadio`: Quote · Citation · Link for quotes and excerpts, Text · Citation · Link for own
     notes.
  6. **Keys.** Enter inserts in the selected format; Ctrl+Enter inserts a citation; Alt+1..6 select formats, with
     Alt+5 P1 and inert; Esc returns to the caret.
  7. **Inserting.** `format_insert(InsertTarget::Entry)` is followed by `insert_payload(StoredAnchor)` and then
     `record_insertion`, as one undo step.
  8. **States.** A read-only essay does not open the popover and shows the reason. "No notes match" and the empty-book
     copy are shown.

#### essay-tab: EssayTab assembly (M)
- **Owns:** `ui/cb-ui-editor/src/tab/**`, `tests/tab_*.rs`, `examples/demo.rs`.
- **Spec:** studio-ui.md §4.1 Layout and page header, §2.5, §9.1 Essay rows; this plan §2.3.
- **Acceptance:**
  1. **Composition.** EssayTab composes the page header, EssayToolbar, FindBar, EssayView and a RightPanel with the
     InspectorPanel.
  2. **Page header.** The breadcrumb parent opens the palette scoped to Essays. The actions are Focus mode, Export
     (Markdown, Word document, HTML, Print…) and ⋯ (Rename…, Move to…, Reveal in Explorer, Snapshots…, Notes used here,
     Show/Hide inspector, Copy as Markdown, Move to trash, Open trash folder).
  3. **Attachments.** `spell::attach` and `providers::attach` are called. The Essay actions route to `files::*`,
     `open_insert_picker` and `open_writing_actions`.
  4. **External change** is checked on window activation.
  5. **TabView.** It reports `kind`, `tab_title`, `tab_state` (the path), `tab_marker`, `close_check` (unsaved with
     autosave off, or a failed save), `region_focus` (Toolbar, Main, RightPanel) and `status_text`.
  6. **Registration.** `register` installs the `TabKind::Essay` factory, the bus handlers (`NewDocument`,
     `OpenDocument` with `at`, `InsertAtCursor` for the target or last-focused essay, `FocusEssay` with the 600 ms
     flash, or a static highlight under reduced motion) and the palette commands.
  7. **End to end in a Workspace (FakeCore).**
     - Open an essay, type, autosave, close, then restore from the session.
     - Insert from a fake bus request into the last-focused essay while another tab is active.
     - The status line "Inserted in {title} · Show" appears, and Show focuses the essay and flashes the block.

#### ui-capture: Capture dialog (M)
- **Owns:** `ui/cb-ui-book/src/capture/**`, `tests/capture_*.rs`.
- **Spec:** studio-ui.md §4.4, §9.1 CaptureBar, §10 Kept pill; DESIGN F1.
- **Acceptance:**
  1. **Dialog.** 688 px, 164 px from the top. The entity is pre-built, so opening takes one frame. Opening sends
     `prewarm(Primary)`. It handles the bus `OpenCapture` with a prefill.
  2. **Text field.** A serif 19/29 Textarea that auto-grows from 2 to 10 lines. Enter inserts a newline.
  3. **Chips.**
     - The Kind chip comes from `cb_text::capture::parse_capture`, with the Ctrl+Shift+K cycle and a menu.
     - The context chip has an X and Alt+C.
     - The author chip appears only when one is found.
     - The Private chip appears only when private (Alt+P).
  4. **Keeping.** Ctrl+Enter mints `Capture::id` and calls `capture`.
     - On Ok, the Kept pill "✓ Kept · {Kind}" shows and focus returns to the saved handle.
     - On failure, the text stays with "Not kept yet: {reason}. Press Ctrl+Enter to try again.", and a retry reuses
       the id (FakeScript `fail_captures`).
     - Alt+Enter keeps and opens the note.
  5. **Draft.** `save_draft` runs 300 ms after each change, and `load_draft` restores it. Esc keeps the draft.

#### ui-book-list: note list, filter, views, verbs (L)
- **Owns:** `ui/cb-ui-book/src/list/**`, `tests/list_*.rs`.
- **Spec:** studio-ui.md §4.2 (header, list, views, Archived/Trash, keys, undo, states), §8.2; G6, G21, G26 (wave-A
  rules); cb_text::query.
- **Acceptance:**
  1. **Header.** A filter field (300 x 30). The `kind:`, `#tag`, `author:`, `in:` and `is:` parts are parsed with
     `parse_query` and shown as quiet inline tokens; `facets()` is never called.
  2. **View and sort.** The View menu holds List, Archived and Trash. The sort menu holds Newest, Oldest, Recently
     opened and A to Z, plus Best match only while filter text is present.
  3. **Groups.** Rows are grouped Today / This week / Earlier, and empty groups are hidden. Rows are NoteRows. The list
     uses `ListState` with `searchable(false)` and pages of 100 (`has_more` / `load_more`).
  4. **Views.** All, Inbox (`inbox: true`), Quotes, Thoughts, Questions, Folio (`collection`), Archived
     (`archived: Only`) and Trash (`trashed: Only`).
  5. **Selection.** When a row leaves the view, selection moves to the next row, or the previous one at the end.
     Selection calls `mark_seen` (debounced).
  6. **Keys (BookList context).**
     - Up/Down move; Enter emits `OpenFullPage`; Esc clears the filter and never switches tabs; `/` and `Ctrl+E` focus
       the filter.
     - A archives (`patch_entry { archived: Some(true) }`); Del trashes (`delete_entry(SoftDelete)`); Restore in
       Archived/Trash uses the inverse calls.
     - M marks reviewed, Inbox only; P toggles private; R calls `enrich(.., force: true)`; I inserts in the default
       format through the bus; Shift+I opens the format menu; D discusses.
     - E, T and C emit events for ui-book-edit and are not exercised here.
  7. **Undo.** One level. Each verb shows its §8.2 line, and `Ctrl+Z` runs the inverse call, tested for every verb.
  8. **States.** The empty book, empty views or filter, skeleton after 150 ms, and the database-error Alert each have
     their exact copy.

#### ui-history: Version history (M)
- **Owns:** `ui/cb-ui-book/src/history/**`, `tests/history_*.rs`.
- **Spec:** studio-ui.md §4.3, §6, §9.1 VersionHistory; G1, G2 (wave-A rules in §5).
- **Acceptance:**
  1. **Dialog.** 720 px, centred: a 52 px header, a 232 px list (`#141519`) and a 60 px footer. It handles the bus
     `ShowVersionHistory`.
  2. **Rows.** Built per §5 G1, newest first: "Current version", "Original" ("As captured · …"), "Your edit",
     "AI rewrite" and "AI rewrite (not used)". Icons are Sparkles or PenLine.
  3. **Glosses and verbatim kinds.** A gloss never appears. Quotes and excerpts list originals only.
  4. **Initial selection.** Original when the current version is an AI rewrite, otherwise the newest non-current
     version.
  5. **Right pane.** The text in serif 20/31 (italic for quotes) and the context line per §5 G2. There is no diff and
     no score.
  6. **Footer.**
     - Copy text, whose label changes to "Copied" for 1.5 s.
     - Restore through `set_headline`, after which the dialog closes and "Restored …" is announced.
     - Restore is hidden for older originals.
     - A failed restore shows an inline line in the footer.
  7. **One version.** "This note has only one version."
  8. **Keys.** Up/Down, Ctrl+C, Ctrl+Enter, Esc.

#### ui-book-detail: BookView, detail panel, full page (L)
- **Owns:** `ui/cb-ui-book/src/book/**`, `src/detail/**`, `src/page/**`, `tests/{book,detail,page}_*.rs`,
  `examples/demo.rs`.
- **Spec:** studio-ui.md §4.2 (detail panel, rewriting, full page, states), §7; G1, G14, G20, G21 (wave-A rules).
- **Acceptance:**
  1. **BookView.**
     - It composes the PageHeader (breadcrumb "Common Book › {view}"), the NoteListView and a 360 px RightPanel with
       NoteDetail; the panel follows the selection.
     - It implements TabView: a singleton whose state is `BookViewState`.
     - It handles the bus `OpenBook` and `OpenEntry`, and registers the Book and Entry tab kinds.
  2. **Detail header.** Kind, "· Today, 10:42" and Private, plus Open as full page and ⋯.
  3. **Headline.** The current text (`display_text`), serif 19/28 (italic with the attribution for quotes). When
     `RefinementReady` / `EntryUpdated` arrives it cross-fades in place, with a 120 ms height animation; both are
     instant under reduced motion.
  4. **Text lines under the headline.**
     - The gloss line "In other words: …" (the newest Ok Gloss).
     - Tags: at most 5, no "+N"; clicking one filters.
     - The near-duplicate line with Merge (after an alert) and Keep both (`resolve_duplicate`).
     - The attribution caution in `#D9A441` with "Why?".
  5. **Actions.**
     - Insert in essay goes to the last-focused essay in the default format. With no essay open it is disabled but
       focusable, with "Open an essay first".
     - Shift-click, Alt-click and the context menu choose the format.
     - Discuss is next to it.
  6. **Sources and Related.** Sources shows at most 3, with "Finding more" and an 11 px spinner while stages run, and
     Cite, Open and Not relevant on hover. Related shows at most 3.
  7. **⋯ menu.**
     - Change kind ▸, through `patch_entry { kind }`.
     - Rewrite ▸ Again, Concise, Formal, Aphorism or Expand, through `refine`; not shown for quotes and excerpts. The
       status line is "Rewriting this note…"; a flagged result shows "Couldn't rewrite this without changing its
       meaning.".
     - Version history…, through `history::open`.
     - Mark as reviewed, Inbox only.
     - Find more sources.
     - Copy text.
     - Archive and Move to trash.
     - In Archived/Trash the primary button is Restore.
  8. **Full page.** An Entry tab at a 640 px measure, with collapsed Used in and Sent to the internet sections.
     Dialogues stays hidden (§5).
  9. **States.** Nothing selected; Sources unavailable (offline, private, error); the selected note removed elsewhere.

#### ui-book-edit: in-place editing, tags, folios (M)
- **Owns:** `ui/cb-ui-book/src/note_editor/**`, `src/tags/**`, `src/folios/**`, `tests/{note_editor,tags,folios}_*.rs`.
- **Spec:** studio-ui.md §4.2 (Editing a note, Tags, Folios), §9.1 NoteEditor/TagEditor/FolioPicker; G22, G23 (wave-A
  rules).
- **Acceptance:**
  1. **Starting an edit.** E, ⋯ Edit text and a double-click on the headline turn it into a Textarea with identical
     metrics, so nothing moves. The caret goes to the end. The status shows "Ctrl+Enter to save · Esc to cancel".
  2. **Quotes.** The attribution becomes an Input, and Tab moves to it.
  3. **Saving.** Ctrl+Enter, a selection change or a blur saves through the §5 G23 sequence (`user_source` through
     `patch_entry`). Esc restores the text.
  4. **Saving states.** "Saving…" appears after 150 ms. A failure keeps the text with "Couldn't save: {reason}. Your
     text is still here.".
  5. **TagEditor.** A 280 px popover with chips and an X on each. Enter adds through `tags_add`. Backspace in an empty
     field removes through `tags_remove`. Esc closes. `Role::Dialog` "Tags". There is no completion list (§5).
  6. **FolioPicker.** A 280 px popover. "Find or create a folio…" lists manual folios, checked when the note is in
     them; choosing a checked folio removes the note. New folio… calls `create_collection(Manual)` and then adds the
     note. The line "Added to {folio} · Undo" shows.
  7. **BookList verbs.** E, T and C from the list open these.

#### ui-composer: dialogue composer (M)
- **Owns:** `ui/cb-ui-dialogue/src/composer/**`, `tests/composer_*.rs`.
- **Spec:** studio-ui.md §4.7 Composer and attention, §9.1 Composer.
- **Acceptance:**
  1. **Frame.** Max 680 wide, `#17181C`, radius 10. The Textarea is 14/22, auto-grows from 1 to 8 lines, and submits on
     Enter; Shift+Enter is a newline.
  2. **Move chips.** Inside the frame, from `set_moves`. Alt+1..4 emit `Submit` with `move_id`.
  3. **Send and Stop.** Send becomes Stop while streaming. Esc emits `Stop`. Enter does nothing while streaming, and
     the draft is kept.
  4. **Steer.** "Steer the next reply…" adds the one-line Input, which is sent once in `TurnOptions.steer`.
  5. **Other keys.** Alt+R → `Regenerate`, Alt+E → `EditLast`, Alt+. → `Continue`.
  6. **Attention.** `Composing` while it has focus and text; `Idle` after 60 s.
  7. **Disabled.** Disabled but focusable with the reason and Start (`retry_ollama`).

#### ui-keep-insights: Keep insights dialog (M)
- **Owns:** `ui/cb-ui-dialogue/src/keep/**`, `tests/keep_*.rs`.
- **Spec:** studio-ui.md §4.10, §9.1 KeepInsights.
- **Acceptance:**
  1. **Dialog.** 640 px, 108 px from the top, with the header "Keep insights from *{title}*".
  2. **Loading.** `harvest(id)` shows skeleton rows and "Reading the dialogue…" after 150 ms.
  3. **Rows.** One per candidate, checked by default.
     - The focused row expands to an editable Textarea with the authorship line "Your words" or "Summarised by
       {model}".
     - Editing a model summary makes it "Your words, edited", saved as user-authored.
     - The accessible names include the authorship.
  4. **More from this dialogue.** A collapsed section with the thesis, the open questions and the objection, each
     unchecked.
  5. **Keeping.** Ctrl+Enter calls `save_insights` and shows the Kept pill "✓ Kept · Insights". With nothing checked
     the button is disabled but focusable, with "Select something to keep".
  6. **States.** Empty ("Nothing to keep yet. Keep talking."), the error Alert with Try again, and a save failure in
     the footer.

#### ui-dialogue: DialogueView, transcript, header, context panel, modes (XL)
- **Owns:** `ui/cb-ui-dialogue/src/{view,transcript,header,context_panel,modes}/**`, `src/tab.rs`,
  `tests/dialogue_*.rs`, `examples/demo.rs`.
- **Spec:** studio-ui.md §4.7, §9.1 Dialogue/Message/ModePicker, §10 streaming; G8, G13, G19, G24 (wave-A rules).
- **Acceptance:**
  1. **Opening.** It handles the bus `StartDialogue`, `OpenDialogue` and `NewDialogue` through `open_tab`. TabView state
     is the DialogueId. A new dialogue shows the ModePicker; Enter starts it.
  2. **Header.**
     - The breadcrumb.
     - The mode button "{mode} ▾", whose menu runs `dialogue_control(SwitchMode)` and sends `prewarm` when opened.
     - The PhaseStrip, hidden for modes without phases.
     - The ⋯ menu: Keep insights…, Rename…, Challenge ▸, Reply length ▸, Steer…, Think more deeply (Ctrl+T), Use the
       deep model (only when installed), Next phase (Alt+N) and Archive. Export stays hidden (§5).
  3. **Transcript.** Built with MessageScroller and TopFade.
     - The seed is collapsible.
     - User turns are right-aligned bubbles; assistant turns are serif 17/29 with the final question in weight 600.
     - Thinking is collapsed as "Thought for N s".
     - Speaker names exist only for screen readers.
     - It follows the tail, and "Jump to latest" appears after the user scrolls up.
     - Turns are focusable, and the Message keys (K, C, R, E, Up/Down) work.
  4. **Streaming.**
     - Deltas arrive through `push_str` with the 300 ms fade and a 30 ms stagger.
     - `Restarted` fades the partial text over 120 ms.
     - "Stopped" shows with Continue.
     - The error Alert has Try again and Keep what's there.
     - Waiting markers appear after 150 ms (§5 G24).
     - "Deep thinking was closed…" shows when that notice is routed.
  5. **Turn actions.** They call `send_turn`, `stop_turn`, `regenerate`, `edit_and_resend` and `continue_reply` from
     `ComposerEvent`s. A `CoreError::is_busy` error keeps the draft.
  6. **Keep this.** On a user turn it sends the bus `OpenCapture` (Insight kind, a context chip and Dialogue origin).
     On an assistant turn it calls `save_insights` with model authorship and shows the Kept pill.
  7. **Context panel.** Use my book through `SetUseBook`, with the explanation lines (§5 G8). The state card comes from
     `ModeStateView.card`.
  8. **Transcript size.** `Ctrl+=` / `Ctrl+-` / `Ctrl+0` change it from 90% to 150%.
  9. **Attention.** `AwaitingReply` lasts from send until `TurnFinished`.

#### ui-settings-models: Models page and model advisor (L)
- **Owns:** `ui/cb-ui-settings/src/models/**`, `tests/models_*.rs`.
- **Spec:** studio-ui.md §4.8 Models page and advisor; G3, G4, G25, G27 (wave-A rules).
- **Acceptance:**
  1. **Ollama card.** Running, External and Not installed states, with Get Ollama, Check again and Start
     (`retry_ollama`).
  2. **Model cards.** Primary and Fast are ModelCards.
     - Status per §5 G3.
     - Speed: "Fast enough for conversation" when calibration tok/s is at or above `primary_min_decode_tok_s`
       (tooltip "About N tokens per second"), "Slow for conversation" below it, or "Not measured yet" with Measure now
       (`calibrate`).
     - "On the GPU N% of the model", from `loaded.vram_ratio` while loaded, otherwise `calibration.vram_ratio`.
     - Recalibrate and "Last measured {relative}".
  3. **Optional models.** The Embedding switch is written through `update_settings`. The Deep model downloads through
     `pull_model` with Progress, "x of y GB · About N minutes left" and pause/resume (drop the stream / call again).
     Downloads are disabled while offline.
  4. **Advanced.** Conversation memory, GPU for background, one model at a time, and "When another app's model is in
     the way" (`allow_evict_foreign`). Each is one `SettingsOp::Set` per field.
  5. **Warning Alerts.** They come from `pending_warnings`, with their actions.
  6. **Model advisor.** A 560 px dialog: installed models that fit, a Benchmark button (`benchmark(name)`) that replaces
     the row's line, Use on the selected row (`update_settings /models/primary/name`), and a collapsed "Not
     recommended on this PC" group.
  7. **Search.** `search_rows()` covers every row of the page.

#### ui-settings: Settings shell and pages (L)
- **Owns:** `ui/cb-ui-settings/src/{view,pages}/**`, `src/tab.rs`, `tests/settings_*.rs`, `examples/demo.rs`.
- **Spec:** studio-ui.md §4.8 (layout, other pages, behaviour, states); §5 G16, G28 (wave-A rules).
- **Acceptance:**
  1. **Tab.** The Settings tab is a singleton: the gear shows pressed and the bus `OpenSettings { section }` is
     handled.
  2. **Layout.** A 216 px section nav and content at max 680 with 28/48 padding. Cards are `#16171B` with radius 10.
  3. **Pages.**
     - General: Theme shows Studio Dark only; Interface size 100/112.5/125/150% (also through `theme::set_ui_scale`);
       Reduce motion per §5; Open at start.
     - Writing: Essays folder; Prose font (Source Serif 4, Georgia, Cambria, Segoe UI); Autosave; Spelling language;
       Smart punctuation; Citation style.
     - Common Book: Refine new notes; Refinement style; New notes are private.
     - Sources: per-source switches and the two opt-ins with the exact §4.9 copy; the OpenAlex key with Set / Replace
       / Clear through `update_secrets`, never displayed; Download Gutenberg catalogue (stream with progress).
     - Privacy: Work offline; What leaves this PC; Sent to the internet (sheet).
     - About: version; Show logs / Show data folder (`paths()`); Recent messages (`recent_messages`); Licences (the
       OFL texts from `fonts::licenses`, Lucide, and the third-party notices).
  4. **Saving.** Every change is exactly one `SettingsOp::Set` for the changed pointer, and the status bar says
     "Changes are saved as you make them".
  5. **Search.** It filters rows across pages by title, description and keywords, Models included through
     `models::search_rows`. With no match it shows "No settings match "…".".
  6. **Read-only.** A settings file from a newer version disables every control (focusable) with the §4.8 reason.

#### ui-welcome: first-run Welcome (M)
- **Owns:** `ui/cb-ui-settings/src/welcome/**`, `tests/welcome_*.rs`.
- **Spec:** studio-ui.md §4.9; G4, G5, G25 (wave-A rules).
- **Acceptance:**
  1. **Layout.** An 880 x 440 card with a 256 px steps rail and the title strip with the brand tile. There is no
     sidebar, tabs or status bar.
  2. **Step 1, folder.** The folder comes from `prompt_for_paths` and is written to `/library_dir`.
  3. **Step 2, local AI.** All §4.9 states: not installed, not running (Start = `retry_ollama`), too old, not enough
     disk space, downloading (`pull_model` with Progress, size from `PullProgressView.total`), paused, failed with
     Retry, and offline. Then the helper models download in sequence, and "Until it finishes, dialogues use
     qwen3.5:4b." shows when that applies. It never calls `calibrate`.
  4. **Step 3, sources and privacy.** The switches and the two opt-ins with the exact copy, both off by default, plus
     What leaves this PC.
  5. **Finishing.** Start writing writes `consent_version = CONSENT_VERSION` and `first_run_done = true`, then emits
     `Finished`.
  6. **Resuming.** It starts at the first step that is not done.
  7. **needs_first_run.** Its truth table is tested.

### 6.3 Wave B units (after the core build)

Wave-A ownership ends when wave A is complete. The B units below take ownership of the files they list.

#### b-merge: merge the staging workspace (M)
- **Owns:**
  - the root `Cargo.toml` (members and GUI pins) and the root `Cargo.lock`;
  - the move `ui/cb-richtext` → `crates/cb-richtext`, and the deletion of `ui/Cargo.toml` and `ui/Cargo.lock`;
  - the `check-dag` and `check-contracts` modules of `xtask`;
  - `docs/contracts.md` (folding in `docs/contracts-ui.md`);
  - `ui/cb-ui-kit/tests/ui_rules.rs` (moved into xtask).
- **Depends on:** every wave-A unit, and the core-build workflow (cb-core implemented, conformance green).
- **Acceptance:**
  1. `cargo build`, `cargo clippy -- -D warnings` and `cargo test --workspace` pass in the root, with every UI crate as
     a member.
  2. `cargo xtask check-dag` enforces §2.2, including the `cb-richtext` and `cb-ui-richtext` rows, the
     `.load_document(` rule and the bans.
  3. Every version that was shared between the two lockfiles is unchanged.
  4. `cargo tree -p cb-richtext` has no gpui.

#### b-contract-delta: apply contract-delta-v1.3 (XL)
- **Owns:**
  - the core-crate files that `contract-delta-v1.3.md` §5 lists per step: cb-types, cb-text, cb-settings, cb-store,
    cb-api (`api.rs`, `fake/**`, `conformance/**`, tests), cb-core, cb-docs, cb-llm, cb-dialogue;
  - the DESIGN.md sections the delta names (F4, §4.1, §4.3, §4.16, §5, §9.6 types);
  - the compile-only fixes in `ui/**` (new match arms, new struct fields) that keep the UI building with wave-A
    behaviour.
- **Depends on:** b-merge.
- **Acceptance:**
  1. Steps D1–D8 are applied in order. Each step leaves `cargo build/clippy/test --workspace` green.
  2. Every new conformance case passes against FakeCore and against the real core with fakes.
  3. The settings v1→v2 migration tests pass.
  4. The store migration tests pass, including the CHECK list for `heading_map`.
  5. `format_insert(BlockQuote)` produces the new text in both cores.

#### b-essay: close the essay gaps (M)
- **Owns:** `ui/cb-ui-editor/src/{essay,inspector}/**` and their tests.
- **Depends on:** b-contract-delta.
- **Spec:** richtext-editor.md §12.5; G7, G9, G12, G15; contract-delta §§ R1, R2, G7, G12, G15.
- **Acceptance:**
  1. **Heading map.** Read from `DocMeta.heading_map` on open. It is persisted with `set_heading_map` after detection
     on the first open and after "Use a title".
  2. **Meta line.** It shows "Draft ·" when `DocMeta.status` is "draft".
  3. **Discuss list.** The Discuss segment lists the 3 most recent dialogues about the essay
     (`list_dialogues { about_doc }`).
  4. **Cite.** Shown on Sources rows (`InsertTarget::Source`), with the expiry error copy.
  5. **New block-quote text.** It renders as a quote whose attribution paragraph paints no citation.
  6. **Dates.** They use `cb_text::time`.

#### b-shell: close the shell gaps (M)
- **Owns:** `ui/cb-ui-kit/src/{init,pump,time}.rs`, `src/shell/{sidebar,session,status_bar}.rs` and their tests.
- **Depends on:** b-contract-delta.
- **Spec:** G3, G9, G16, G26.
- **Acceptance:**
  1. **Footer.** The sidebar footer shows `SystemStatus.roles[Primary]` readiness.
  2. **Inbox menu.** The Inbox context menu has Mark all as reviewed (`mark_inbox_reviewed`), and "Inbox cleared ·
     Undo" calls `set_reviewed(ids, false)`.
  3. **Session.** It uses `sidebar_collapsed`, `right_panel_visible`, `inspector_segment` and `book_detail_visible`.
     The old fields are read once for migration.
  4. **Motion and theme.** `MotionPref` maps to `ReduceMotionPreference` System, Reduce or Allow. `ThemeChoice` is
     honoured: StudioDark, and other values are treated as StudioDark.
  5. **Dates.** `time.rs` re-exports `cb_text::time`, and the local implementation is deleted.

#### b-palette: palette results (S)
- **Owns:** `ui/cb-ui-kit/src/palette/**` and its tests.
- **Depends on:** b-contract-delta.
- **Spec:** G10.
- **Acceptance:**
  1. A Sources group (`SearchHitKind::Resource`) shows the detail line "Graver · 2007 · Book".
  2. Dialogue title hits use `SearchHitKind::Dialogue`.
  3. Essay rows show their section heading (`SearchHit.detail`).
  4. Opening a Doc hit maps `DocPosition` to `DocTarget` and scrolls there.

#### b-book: close the Common Book gaps (L)
- **Owns:** `ui/cb-ui-book/src/{list,book,detail,page,history,note_editor,tags}/**` and their tests.
- **Depends on:** b-contract-delta.
- **Spec:** G1, G2, G14, G20, G21, G22, G23, G26.
- **Acceptance:**
  1. **Version history.** It uses `entry_versions` (`is_current`, `restorable`) and `restore_version`, including older
     originals. The context line uses `capture_context`.
  2. **Editing.** In-place editing uses `edit_text`.
  3. **Tags.** TagEditor completion comes from `complete_tags`, with no counts.
  4. **Trash.** It shows "Deleted for good after {date}" from `trashed_at`.
  5. **Status.** "Researching N notes" comes from `SystemStatus.entries_in_progress`.
  6. **Full page.** The Dialogues section uses `list_dialogues { seed_entry }`.
  7. **Mark all reviewed.** The palette command "Mark all as reviewed" is registered.

#### b-dialogue: close the dialogue gaps (M)
- **Owns:** `ui/cb-ui-dialogue/src/**` and its tests.
- **Depends on:** b-contract-delta.
- **Spec:** G8, G13, G19, G24.
- **Acceptance:**
  1. **Context panel.** It lists `dialogue_book_notes` (up to 5).
  2. **Modes.** The mode menu and picker use `dialogue_modes()` names and blurbs. The recommended mode comes from
     `recommended_mode(seed)`.
  3. **Export.** Export… calls `export_dialogue` (Markdown, Word, HTML).
  4. **Waiting.** Markers map `WaitKind` to the §4.7 copy. ForeignModel shows the inline Alert and puts the draft back
     into the composer.

#### b-settings: close the settings gaps (M)
- **Owns:** `ui/cb-ui-settings/src/**` and its tests.
- **Depends on:** b-contract-delta.
- **Spec:** G3, G4, G5, G16, G25, G27, G28.
- **Acceptance:**
  1. **Models page.** Cards use `roles` readiness. Sizes and the memory need come from `model_offers`.
  2. **Welcome.**
     - It shows sizes before download.
     - It runs `calibrate_automatic` after the Primary download, without asking.
     - It reopens at `first_run_step`.
  3. **General and Writing.** General offers Reduce motion as Follow Windows / On / Off (`MotionPref`). Writing offers
     Default zoom (`editor.zoom`, 80–200%).
  4. **Advisor.** It shows the stored per-model benchmark results (`MachineFacts.benchmarks`).
  5. **Privacy.** Keep / Clear recent model requests (`keep_llm_audit`, `clear_llm_audit`) and Clear logs
     (`clear_logs`).

#### b-app: app/common-book (XL)
- **Owns:**
  - `app/common-book/**`: `Cargo.toml`, `src/**`, `build.rs`, and `res/` with `app.ico` (from
    `ui/cb-ui-kit/assets/brand`) and the ICON + VERSIONINFO `.rc`. There is no RT_MANIFEST, because gpui embeds it.
  - `app/common-book/tests/**`;
  - the bench-guard module of `xtask`.
- **Depends on:** b-merge, b-contract-delta, b-essay, b-shell, b-palette, b-book, b-dialogue, b-settings.
- **Spec:** DESIGN §6.4 (main order, quit tiers), §9.6 (DB won't open), §11 (high contrast, crash notice); studio-ui.md
  §2, §2.5 (Quitting overlay), §4.9, §4.11, §11; richtext-editor.md §13 plan items 5 and 7.
- **Acceptance:**
  1. **main() order.**
     - The panic hook, then `guard::register_main_thread`.
     - The single-instance check, which forwards paths, before settings, the DB or `cb_core::start`.
     - Settings, then the core, then `gpui_kit::init`.
     - `cb_ui_kit::init(.., AppPaths)`.
     - Every crate's `init`.
     - The window from `TitleBar::window_options()` at 1440 x 900 (minimum 960 x 600) inside `Root`.
     - Welcome when `needs_first_run`, otherwise the Workspace restored from `session.json`.
     - Then the Recovered text dialog, then the crash notice.
  2. **DB won't open.** The window offers Restore from backup / Show data folder / Quit.
  3. **High contrast.** It is detected with `SystemParametersInfoW(SPI_GETHIGHCONTRAST)` + `GetSysColor`, at start, on
     activation and on appearance change, inside one `#[allow(unsafe_code)]` module, and passed to
     `theme::apply_high_contrast`.
  4. **Quit.**
     - Quitting runs `prepare_quit`.
     - The "Closing…" overlay shows.
     - `shutdown(1.5 s)` runs.
  5. **Keymap.** The full keymap (every crate) is installed once, and the conflict test passes on the full set for
     three layouts.
  6. **End-to-end.**
     - Capture to Ready with FakeOllama.
     - Insert from Common Book into an essay across crates, through the bus, as one undo step.
     - A 1k-capture soak and a 200-turn dialogue soak.
     - The crash and recovery drill.
  7. **Frame timing.** The `profiler`-feature frame timing confirms sibling views are cached.
  8. **Benches.** The richtext-editor.md §13 bench-guard rows run in `cargo xtask bench-guard` with committed
     baselines.
  9. **Install.** `cargo xtask dist` and `install` produce the exe, which shows the icon and version in Explorer.

## 7. Mapping from the old unit rows

| Old unit (DESIGN.md v1.2 §13, richtext-editor.md §17) | New units |
|---|---|
| ui-kit | ui-theme, ui-core, ui-components, ui-shell-chrome, ui-tabs, ui-workspace, ui-palette (Paper/Ink/Sepia themes, MarginView glue and resizable panels are dropped) |
| ui-editor-core | essay-integration (EssayView over RichTextView), essay-providers, essay-tab; the tree-sitter editor, `PreviewView` and lsp-types providers are dropped |
| ui-editor-library | The library tree is dropped (Studio has no library pane: essays come from sidebar recents and the palette). The Insert picker moves to ui-insert; folios to the sidebar (ui-shell-chrome) and FolioPicker (ui-book-edit) |
| ui-editor-files | essay-files (Recovered text without diff; Reload / Keep mine without Compare) |
| ui-book | ui-book-list, ui-book-detail, ui-book-edit, ui-history, ui-capture (no Table, no facets, no Nearby, no entry-page diff) |
| ui-dialogue | ui-dialogue, ui-composer, ui-keep-insights (no Study segment) |
| ui-settings | ui-settings, ui-settings-models, ui-welcome |
| integration | b-merge, b-app |
| editor-p1 | after the MVP (P1 plan); its inert P1 actions are already declared and bound in wave A |
| rt-scaffold | ui-scaffold (manifests, `lib.rs`, stubs, contracts) and rt-model (`model.rs`, `inline.rs`) |
| rt-markdown, rt-edit, rt-query, rt-layout, rt-view, rt-decorations, rt-bench | the same ids, with paths re-rooted to `ui/`; rt-edit's fuzz moves to rt-fuzz (it needs the codec) |
| essay-toolbar | essay-toolbar |
| essay-integration | essay-integration, essay-find, essay-providers, essay-tab |

## 8. Risks for this build

| # | Risk | Mitigation |
|---|---|---|
| 1 | Concurrent root work breaks a path dependency mid-build | Wait and retry (§1.4). The core APIs are frozen, and UI units never patch crates/ |
| 2 | The two lockfiles diverge, so the merge changes shared versions | The staging lock is seeded from the root lock (§1.3); acceptance compares them; b-merge re-checks |
| 3 | DirectWrite exposes the variable fonts' named instances differently than FONTS.md infers (same width for 400/600, extra opsz families) | ui-theme tests it first (acceptance 4–5). The fallback is the static TTFs of FONTS.md §3 (same embedding code) |
| 4 | Stubs panic in tests of units that do not own them | The composition is ordered (§6.1), and the rule in §2.3 says a unit's tests never run code owned by a unit it does not depend on |
| 5 | FakeCore's real-time thread makes UI tests flaky | `latency: ZERO`; `allow_parking` + bounded `wait_until` only where streams are needed; no fixed sleeps |
| 6 | gpui-component's Settings shell or Stepper cannot be restyled to Studio | studio-ui.md §4.8/§4.9 fallbacks: a built nav + Scrollable frame; a built StepsRail |
| 7 | AltGr layouts make `Ctrl+Alt` headings and `Ctrl+;` unreachable | `unreachable_chords` plus the alternatives (`Alt+I`, `Shift+F10`, toolbar and palette paths) in every crate's keymap test |
| 8 | The contract delta breaks wave-A UI code | Wave-A rules in §1.4 (struct update syntax, exhaustive matches); b-contract-delta owns the compile fixes |
| 9 | The large units (rt-edit, rt-view, essay-integration, ui-dialogue) overrun | Their files are split so that parts can be reassigned without touching other units; each has a probe to port from (`docs/research/probes/richtext-probe`) |
