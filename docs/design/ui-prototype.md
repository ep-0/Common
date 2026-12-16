# UI prototype: staging workspace and ownership (2026-12-16, reduced rigor)

The Studio UI lives in a separate Cargo workspace, `ui/` (own `Cargo.toml` and `Cargo.lock`), until it is merged into
the root workspace. Nothing in `ui/` may edit the root `Cargo.toml`, `Cargo.lock` or `crates/*`; core crates are
read-only path dependencies (`cb-api` with `fake` for tests/examples, `cb-types`).

Build (PowerShell only; quote paths; at most 8 jobs):

```
$env:CARGO_TARGET_DIR = "C:\Users\evanp\Common Book\target\ui0"
cd "C:\Users\evanp\Common Book\ui"
cargo check --workspace --all-targets -j 8
cargo test -p cb-richtext -j 8
cargo run -p cb-ui-screens --example prototype -j 8      # runs on FakeCore; CB_SCREEN=essay|book|dialogue|settings|capture
```

## Crates, modules and owners

| Crate | Modules | Owner | Public API other agents rely on |
|---|---|---|---|
| `cb-richtext` (no gpui) | `lib.rs` (Document, Block, containers), `edit.rs` (Editor, undo), `inline.rs`, `markdown.rs` (codec) | **B** | `Editor::from_markdown/to_markdown`, edits, `markdown::parse_fragment`. Copied from `docs/research/probes/richtext-probe/src/doc` with its tests. |
| `cb-ui-richtext` | `lib.rs` (RichTextView, actions, `keymap()`), `layout.rs`, `element.rs`, `toolbar.rs` | **B** | `RichTextView::{new, load_markdown, save_markdown, insert_at_caret, command(FormatCommand), word_count, use_studio_style}`, `formatting_toolbar(&Entity<RichTextView>, cx)`, `RichTextEvent`. Copied from the probe's `src/view` with its tests. |
| `cb-ui-kit` | `lib.rs` (`init(cx, core)`, `core(cx)`, `families(cx)`), `fonts.rs`, `theme.rs` (install + colour tokens), `assets.rs` (`StudioAssets`), `shell.rs` (nav rows, tabs, caption buttons, status bar, page header, kbd, card), `palette.rs` (CommandPalette), `workspace.rs` (Workspace, `Screen`, `ScreenFactory`, shell actions/keymap), `events.rs` (the one `CoreApi::subscribe` consumer, re-emitted in gpui) | **A** | `init`, `Workspace::{new, open, activate, close_tab, set_title_for, set_screen_for, set_status, show_overlay, close_overlay, global, go_essays, go_dialogues, go_book_view}`, `WorkspaceEvent::BookView` (Book sidebar sub-rows), `Screen` enum, `set_screen_factory`, `shell::*`, `theme::{c, colors}`, `events::{subscribe(cx, \|this, ev, cx\| ..), hub(cx)}` (use instead of polling or a second `subscribe()`). |
| `cb-ui-screens` | `lib.rs` (`register(cx)`, keymap, `with_workspace`), `essay.rs`, `book.rs`, `history.rs`, `capture.rs`, `insert.rs`, `dialogue.rs`, `settings.rs`, `welcome.rs`, `examples/prototype.rs` | **C** | One view entity per screen (`EssayScreen`, `BookScreen`, `HistoryScreen`, `CaptureOverlay`, `InsertPicker`, `DialogueScreen`, `SettingsScreen`, `WelcomeScreen`). |

Dependency direction: `cb-ui-screens` -> `cb-ui-kit`, `cb-ui-richtext` -> `cb-richtext`. The kit never depends on the
screens: the Workspace creates screens through the `ScreenFactory` global that `cb_ui_screens::register` installs.
Screens reach the Workspace with `cb_ui_screens::with_workspace` (deferred, so it is safe inside a Workspace update).

## Rules for the next agents

- A edits only `ui/cb-ui-kit`; B only `ui/cb-richtext` and `ui/cb-ui-richtext`; C only `ui/cb-ui-screens`. A change to
  another crate's public API is requested from its owner (or done by the owner of the caller in a single, minimal,
  compiling edit if the owner is not running).
- Keep `cargo check --workspace --all-targets` and `cargo test -p cb-richtext` green. Skipped features carry a
  `TODO(prototype)` comment (grep for them to find the backlog).
- Fonts: `ui/cb-ui-kit/assets/fonts` (Inter, Source Serif 4 variable TTFs, OFL texts, `SOURCES.md` with SHA-256s).
  Theme: `ui/cb-ui-kit/assets/themes/studio-dark.json` (copy of `docs/design/studio-dark.theme.json`).
- Icons: only gpui-kit's default icon set is bundled; add any other Lucide icon to `ExtraIcons` in
  `cb-ui-kit/src/assets.rs`, or it renders blank.
- Never run the ollama CLI; tests and the example use FakeCore only.

## State at hand-off

Working on FakeCore (checked by screenshots): Welcome, Essay (load/new, toolbar, autosave, Nearby suggestions, insert
picker, version history), Common Book (views, filter, detail, originals history, pin/archive, "Talk it through"),
Dialogue (mode picker, start, send, polling stream, stop), Settings (models, local-AI status, font licenses), Capture
overlay, command palette. Not done: session persistence, menus, real app binary (needs `cb-core`), merge into the root
workspace (see `ui-plan.md` §1.5).
