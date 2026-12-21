# Common Book: Studio UI specification

> **Built (2026-12-21).** Where this and the code disagree, the code is right. `cb-ui-editor`, `cb-ui-book`, `cb-ui-dialogue` and
> `cb-ui-settings` never existed: their screens are in `ui/cb-ui-screens`. The shortcuts that exist are in `docs/PROJECT.md` §8.
> Kept for the reasons.

Status: approved direction (Studio dark), written 2026-12-16, revised the same day after two review rounds (see "Review resolutions" at the end). This document is normative for the UI crates (cb-ui-kit, cb-ui-book, cb-ui-editor, cb-ui-dialogue, cb-ui-settings) and the app shell. DESIGN.md §9 summarises it.

**Precedence.** Where any other section of DESIGN.md describes UI (the §1 flows' screen wording, §2.1 and §2.2 UI rows, §4.18 UI signatures, §8.5's display rule, §11's recovery dialog, §13's UI acceptance criteria, §14 and Appendix A), this document and DESIGN.md §9 win. §13 below lists each superseded passage and its replacement, so the owners of those sections can apply them and so the UI work units build and test against this document, not against the rejected Paper/Margin design.

| Companion | What it holds |
|---|---|
| `docs/mockups/project/Studio-Write.dc.html`, `Studio-Book.dc.html`, `Studio-History.dc.html` | **Style source of truth** (approved boards). |
| `docs/mockups/project/Studio-Capture.dc.html`, `Studio-Command.dc.html`, `Studio-Dialogue.dc.html`, `Studio-Insert.dc.html`, `Studio-Settings.dc.html`, `Studio-Welcome.dc.html` | The other screens, built from the same CSS. All mockups are 1440 x 900. |
| `docs/design/studio-tokens.json` | Every colour (with its role), type style, spacing step, size, radius, shadow and duration. Values in this document are copied from there. |
| `ui/cb-ui-kit/assets/themes/studio-dark.json` | Runtime theme in gpui-component's `ThemeSet` schema (checked with gpui-kit 1.0.0's own types). |
| `docs/design/richtext-editor.md` | The WYSIWYG essay editor itself (document model, layout, input, undo, Markdown round trip). This document only specifies the chrome around it (toolbar, page, inspector, find bar, popovers) and the commands the toolbar sends. Where the two disagree on editor behaviour, richtext-editor.md wins; where they disagree on how something looks, this document wins. |

**How component names are given.** `component::x::Y` means `gpui_kit::component::x::Y` (gpui-component 1.0.0); `base::Y` means `gpui_kit::base::Y` (gpui-base 1.0.0); `gpui::Y` is gpui 0.3.0 (re-exported as `gpui_kit::*`, the default `gpui-pre` feature); `IconName::X` is `gpui_kit::assets::IconName` (gpui-kit-assets 1.0.0, Lucide 1.43.0; the variant is the file stem in PascalCase, `undo-2.svg` -> `Undo2`). **Verified** means the item was found by grep in the 1.0.0 sources under `%CARGO_HOME%\registry\src\index.crates.io-1949cf8c6b5b557f\` on 2026-12-16; the file (and line, where useful) is given. **Build** means no gpui-kit component fits the design; the note says what cb-ui-kit builds and from which verified primitives.

**Sizes are pixels, not rem.** gpui-component's `Root` sets the window's rem to the theme's `font.size` on every frame (root.rs:981), and every kit size (`text_sm`, `h_8`, `p_2`, …) is rem-based. The theme therefore keeps `font.size` at **16** so kit components keep their designed metrics, and every Studio size in this document is an explicit pixel value set by cb-ui-kit (§3.4).

---

## 1. Principles (user feedback, kept as requirements)

The user rejected the first, "Paper" draft as cluttered and approved Studio. Their feedback is binding. Each requirement below quotes it and says how it is applied and reviewed.

| # | Requirement (user's words) | Applied as | Review test |
|---|---|---|---|
| R1 | "Information overload" (said of the Write sidebar and the Common Book list): avoid it. | Every surface shows only what the current task needs. One primary action per surface. Nothing is shown "in case". | A screenshot of each screen's default state has no element that is not named in §4 for that screen. |
| R2 | "Show minimal info by default; reveal detail on selection or explicit filtering." | Lists show one line per item. Detail (tags, sources, related notes, dates, provenance) appears only in the detail panel for the **selected** item, in Version history, or when the user types a filter or picks a view. | No list row shows tags, sources, status, or more than one line of text. |
| R3 | No counts, badges or metadata soup. | No numbers next to sidebar destinations, views or filters; no `Badge`; no facet counts; no per-row status glyphs or "N sources" figures. New items in the Inbox are marked by one 6 px dot (with screen-reader text "new items"), never a number. **Allowed numbers, and only these:** in the status bar, the essay word count, the selection count ("142 of 1,284 words") and a running activity of at most three items ("Researching 2 notes"; above three it reads "Researching notes"); the find bar's match position ("3 of 12"); the zoom value; download progress and time left (Settings, Welcome); model facts inside an expanded Settings > Models card (speed as a tooltip, share on the graphics card, download size, memory needed, free disk space); a snapshot's word count in its preview header (not in the snapshot list); dates and times. These are status, not inventory. | Grep the UI crates for `Badge::` and for formatted counts in list rows; none allowed. The CI check of §13.3 also rejects `facets(`. |
| R4 | "Do NOT show original-vs-rewritten diffs (strike-through/colors). Keep the original stored, reachable only via a few clicks (e.g. ⋯ → Version history → Original → Restore)." | The current text **is** the note everywhere. No diff view, no strike-through, no colour marking, no "refined" badge, and no AI sparkle on note rows or next to a note's text. The sparkle appears only where model-made things are listed on purpose: the AI-rewrite rows of Version history and the model rows of Welcome and Settings. The original is shown only inside the Version history dialog (§6). Quotes are inserted word for word from the original (F4); the Insert popover says "Inserts word for word" instead of showing both texts. Nothing inserts or copies an original that the user has not seen: there is no "insert the original" format (§4.6). | `diff::Diff` and `DiffState` are not used anywhere in the Studio UI (CI check, §13.3). |
| R5 | Calm, quiet, commercial quality ("the feel of commercial software, not a cluttered prototype"). | One accent colour (indigo). No success toasts. Confirmation is the changed thing itself; the only other confirmations are the 400 ms "Kept" pill after a capture and a status-bar line when the change happened out of sight or removed something from view ("Moved to trash · Undo", "Inserted in On Idleness · Show"; §8.2). A `Notification` appears only for a failed save and for errors that need a decision (§8.1). Spinners and skeletons appear only after 150 ms. Data arriving never shifts the layout. Copy is plain sentence case, without internal words (no "enrichment", "lane", "FTS", "num_ctx", "context length", "tokens", "faith"). | Copy review against §4; motion review against §10. |
| R6 | "WYSIWYG like Word (no visible Markdown marks, real heading sizes) with a traditional formatting toolbar (bold, italic, lists, etc.). Text size = paragraph styles (Title, Heading 1–3, Normal, Quote) plus document-wide zoom/font size; essays stay Markdown files." | The essay page renders styled text only (richtext-editor.md). The toolbar of §5 is always visible above the page. Citation keys are never shown in the page (§4.1). | No Markdown punctuation (`#`, `**`, `>`, `[@`) is visible while editing. |
| R7 | Studio visual style. | 240 px sidebar, title strip with tabs, content panel, optional 320–360 px right panel, status bar; thin-stroke icons (Lucide shapes drawn with a 1.5 px stroke, §3.3); Inter for UI, Source Serif 4 for prose; tokens from studio-tokens.json only. | No literal colour or size in UI code outside cb-ui-kit's `tokens` module. |
| R8 | (Accessibility, carried over from DESIGN.md §9.7.) | Every action is reachable from the keyboard and the command palette; every control has an accessible name and role (§11). | Narrator smoke test (§11). |

---

## 2. Window layout

```
 0 ............................ 240 .................................................... W
+-------------------------------+--------------------------------------------------------+
| Sidebar (app bg #0C0D10)      | Title strip 40: [tab][tab][tab][+] (drag, min 48) [-][□][x] |
|  header 40  [■] Common Book   +--------------------------------------------------------+
|             [collapse]        | Content panel: #131418, 1 px #1F2026, radius 10,        |
|  search 32  Search... Ctrl P  |   margin-right 8, no bottom margin                     |
|  + Capture a thought  Ctrl J  |  +--------------------------------------+------------+ |
|                               |  | Page header 44 (breadcrumb | actions)|  Right     | |
|  Essays                       |  | Toolbar 42 (essays only)             |  panel     | |
|    (sub-rows when active)     |  |                                      |  320/360   | |
|  Common Book                  |  | Main area                            |  #101115   | |
|  Dialogues                    |  |                                      |  1 px rule | |
|                               |  +--------------------------------------+------------+ |
|  footer 28: ● qwen3.5:9b · ready   [gear] | Status bar 28: [document slot]   [system slot] |
+-------------------------------+--------------------------------------------------------+
```

### 2.1 Sizes

| Region | Size | Notes |
|---|---|---|
| Window | default 1440 x 900, minimum 960 x 600 | `WindowOptions` from `component::TitleBar::window_options()` (title_bar.rs:101): client-side title area, native resize borders and snap. |
| Sidebar | 240 px, full window height, on `#0C0D10`, no border | cb-ui-kit `LibrarySidebar` (§2.2). Collapses completely with `Ctrl+\` or its collapse button: width 240 → 0 over 200 ms with `base::motion` (instant under reduced motion); a 28 px expand button then appears at the left end of the title strip. Below 1024 px window width it collapses automatically. |
| Title strip | 40 px, right column only | Tabs start at the left edge of the right column. At least 48 px of empty strip is always kept before the caption buttons as the window drag area (§2.3); caption buttons are 46 px wide, full strip height. |
| Content panel | fills the rest; radius 10; 1 px `#1F2026`; margin-right 8 | Holds page header, toolbar, main area and the right panel. Its top edge touches the title strip, its bottom edge touches the status bar. |
| Page header | 44 px; padding 0 10 0 20; bottom rule `#1F2026` | Breadcrumb left, 28 px icon buttons right (gap 2). |
| Toolbar | 42 px; padding 0 10 0 12; bottom rule | Essays only (§5). The find bar (36 px) opens under it (§4.1). |
| Main area | flex | Essay page: padding 48 (top 48, sides 48), prose column max 640 centred. Lists: full width. Settings: nav 216 + content max 680, padding 28 48. |
| Right panel | Inspector 320 (Write, Dialogue); detail panel 360 (Common Book) | `#101115`, 1 px left rule `#1F2026`. Range 320–360; not user-resizable in v1 (fixed widths keep the page measure stable). |
| Status bar | 28 px, right column only, on `#0C0D10`; padding 0 12; 12 px `#9A9AA4` | Two slots (§2.4). Aligned with the sidebar footer (also 28 px) so the bottom edge reads as one line. |

**Narrow windows.** The prose column keeps 640 px while it can; the page side padding shrinks from 48 to 24 first; if the main area would still be narrower than 560 px the right panel hides itself (it comes back when the window is widened, unless the user hid it). Below 1024 px the sidebar collapses. Nothing scrolls horizontally.

**Focus mode** (`Ctrl+Shift+Enter`): sidebar, page header, toolbar, right panel and status bar fade out (180 ms); the title strip keeps only the caption buttons. The title strip comes back while the pointer is in the top 40 px, while focus is in it (`F6` reaches it), and while the window menu is open (`Alt+Space`). `Esc` leaves focus mode only when nothing inside the page consumes it (§9.4); the same chord always leaves. **Full screen** (`F11`): `Window::toggle_fullscreen()`.

### 2.2 Sidebar (identical on every screen; only the active destination expands)

cb-ui-kit builds the sidebar as `LibrarySidebar`: a 240 px `v_flex` with its own header, a scrolling body and a footer. `component::sidebar::Sidebar` is **not** used: it resets padding and forces its own header, content and footer insets (sidebar/mod.rs:410, :470, :482, :509, :524), a 255 px default width and a right border, it accepts only one item type as content, and `SidebarMenu` adds 8 px between items. Every row is a cb-ui-kit `NavRow` (`div` with `.id()`, hover fill, `Icon` + label, `Role::Link` for sub-rows and `Role::TreeItem` with expanded state for destinations); `SidebarMenuItem` is not used because it forces `h_7` and its own active fill after the caller's style (sidebar/menu.rs:808–828).

| Element | Default | Behaviour |
|---|---|---|
| Header 40 px, padding 0 8 0 16 | 20 px brand tile `#5E5CE6` radius 5 with the app glyph, "Common Book" 13 px 600, small chevron (`#8C8C96`), collapse button (28 px, `IconName::PanelLeft`) | The name and chevron open the workspace menu (Open essays folder, Reveal data folder, Settings, Quit). The empty part of the header is a `window_control_area(Drag)` too. |
| Search field 32 px, padding 6 8 0 | `IconName::Search`, placeholder "Search or run a command…" (11.5 px `#8C8C96`), key-cap at the right | Not a real input: a `SearchTrigger` button that opens the command palette (§4.5) with focus in its query field. The key-cap is `Kbd::binding_for_action(&CommandPalette, ..)` (kbd.rs:75), so it always shows the bound chord (today "Ctrl P"; the approved mockups show "Ctrl K" until the user answers §12 question 1). Key-cap 11 px. |
| Capture row (nav row), padding 8 8 0 | `IconName::Plus` 16 px in `#A5A3FF`, "Capture a thought" 13 px `#B4B4BD`, key-cap "Ctrl J" (from the binding) | Opens Capture (§4.4) and sends `prewarm(Primary)` (§4.7). |
| Destinations (padding 18 8 12, gap 2) | Essays (`FileText`), Common Book (`BookOpen`), Dialogues (`MessagesSquare`); 30 px rows, radius 6, 13 px `#B4B4BD`; **no counts** | The current destination is `#F2F2F4` weight 500 and shows its sub-rows below it (28 px, indent 36, gap 1). Other destinations stay collapsed. Clicking a destination: **Essays** focuses the most recently focused essay tab, else opens the most recent essay, else creates a new essay (§2.5); **Common Book** focuses the Common Book tab (a singleton), else opens it; **Dialogues** focuses the most recently focused dialogue tab, else opens the most recent dialogue, else opens a new dialogue on the mode picker. |
| Essays sub-rows | The 3 most recently opened essays (titles only) | The open essay is the current sub-row (`#1A1B20` fill, `#F2F2F4`). A fourth row "All essays…" appears while the pointer is over the group **or keyboard focus is inside it**, and opens the palette scoped to essays. A recent essay whose file is missing (`RecentDoc.exists == false`) is dimmed (`#8C8C96`); clicking it shows a small popover "Can't find this file. It was moved or deleted outside Common Book." with "Remove from list" (`forget_recent(doc)`). |
| Common Book sub-rows | All notes, Inbox (6 px `#7B79FF` dot when it has new items; screen-reader text "new items"), Quotes, Thoughts, Questions, Folios (chevron; expands to the folio list) | Each is a saved query (§4.2). Inbox has a context menu: Mark all as reviewed. Folios lists **manual folios only** (`CollectionKind::Manual`; an essay's implicit folio is reached from the essay's ⋯ → Notes used here). Each folio row has a context menu: Rename (in place), Delete folio… (alert: "Delete the folio "Stoicism"? Its notes stay in your Common Book." Delete / Cancel). With no folios the expanded list shows one muted row "No folios yet". |
| Dialogues sub-rows | The 4 most recent dialogue titles | "All dialogues…" on hover or keyboard focus, like Essays. |
| Footer 28 px, padding 0 8 | Model button (24 px): 6 px status dot + "qwen3.5:9b" + "· ready" in `#8C8C96`; Settings gear (26 px) at the right | Model button opens Settings > Models. State from `SystemStatus.roles` (G3). Dot colours: ready `#3FB984`; loading or downloading `#7B79FF` ("· loading" / "· downloading"); not running `#8C8C96` hollow ring ("· not running"); a model warning that waits for the user (§8.1) `#D9A441` ("· needs attention"); failed `#E5534B` ("· needs attention"). The gear shows a pressed state while Settings is the active tab. |

### 2.3 Title strip

| Element | Spec | Component |
|---|---|---|
| Strip | 40 px, `#0C0D10`, gap 2; every empty part is the drag region; double-click maximises (OS) | Build `TitleStrip`: `gpui::div()` with `InteractiveElement::window_control_area(WindowControlArea::Drag)` (gpui-0.3.0 src/elements/div.rs:1303; enum in src/window.rs:767). Tabs and buttons inside it stop mouse-down propagation, so nesting them in the drag area is safe. `component::TitleBar` is **not** used: fixed 34 px height, full-window width, 34 px controls (title_bar.rs:48). |
| Tabs | 28 px, radius 7, padding 0 10 (active 0 8 0 10), gap 8, 12.5 px; leading icon 14 px per kind (`FileText` essay, `BookOpen` Common Book and a note opened as a page, `MessagesSquare` dialogue, `Settings` settings); active: `#1A1B20`, `#ECECEF`, weight 500, close `X` (12 px) visible; inactive: `#9A9AA4`, close appears on hover or focus; max width 200, title truncates with an ellipsis; a 6 px `#9A9AA4` dot replaces the close button only when the essay has unsaved changes and autosave is off, or its last save failed (`#E5534B` then) | Build `StudioTabs` on `base::Tabs` + `base::Tab` (gpui-base src/tabs.rs:243, :26): they give `Role::TabList`/`Role::Tab`, roving focus, arrow keys, Enter/Space activation and position-in-set. Each `base::Tab` gets the icon, label and close button as children and is styled entirely in cb-ui-kit. `component::tab::TabBar` is **not** used: its `pill()` variant paints the selected tab in `primary` (#5250D8) at full radius with white text (tab/tab_bar.rs ~286–305), and `Tab::icon(..)` renders an icon-only square tab (tab/tab.rs:650). Context menu per tab: Close, Close others, Reveal in Explorer (essays). |
| New tab | 26 px icon button `IconName::Plus` after the last tab | Opens a menu: New essay (`Ctrl+N`), New dialogue…, Open essay… (`Ctrl+O`). `Button::new(..).ghost().icon(..)` + `DropdownMenu::dropdown_menu` (menu/dropdown_menu.rs:12). |
| Overflow | When the tabs would leave less than 48 px of drag area, the strip stops growing: tabs scroll horizontally inside their own region and a 26 px `ChevronDown` button after the + lists every tab (`DropdownMenu`, checked = active) | cb-ui-kit (`overflow_x_scroll` + `ScrollHandle::scroll_to_item` for the active tab). |
| Caption buttons | Minimize, Maximize/Restore, Close; 46 px wide, full height; glyph 10 px `#B4B4BD` drawn with Segoe Fluent Icons (E921, E922/E923, E8BB; fallback Segoe MDL2 Assets); hover `#1A1B20`, Close hover `#C42B1C` with white glyph | Build `CaptionButtons`: three `div`s with `window_control_area(WindowControlArea::Min / Max / Close)`, so Windows 11 snap layouts appear on hovering Maximize. Accessible names "Minimize", "Maximize"/"Restore", "Close". |
| Expand sidebar | 28 px `IconName::PanelLeft` at the strip's left edge, only while the sidebar is collapsed | Ghost `Button` with `accessibility_label("Show sidebar")`. |

Dialogs dismiss on a click below `TITLE_BAR_HEIGHT` (34 px, dialog.rs:802), so a click in the strip's lowest 6 px closes an open dialog. This is accepted (it behaves like a click outside the dialog); cb-ui-kit sets `SheetSettings.margin_top = 40` and `NotificationSettings.margins.top = 56` so sheets and notifications clear the 40 px strip (§3.4).

### 2.4 Status bar

One line with two slots, each holding at most one item (one message plus at most two links). Separators are a decorative `·` (`#6E6E78`, aria-hidden). Text 12 px `#9A9AA4`; links `#A5A3FF`. `component::status_bar::StatusBar::new().left(..).right(..)` (status_bar.rs:33; Styled: height 28, background transparent so the app background shows). Each slot is a polite `LiveRegion` for the messages marked "announced".

**Left slot: the document and the current screen.** Highest priority first; a higher item hides a lower one until it ends.

| # | Item | When | Copy |
|---|---|---|---|
| 1 | Failed save | Any open essay's last save failed. Shown on **every** screen until a save of that essay succeeds; never hidden by anything. Also raises one `Notification` (§8.1). Announced. | On that essay's tab: `#E5534B` "Not saved: {reason}" + "Retry". On other tabs: `#E5534B` "On Idleness isn't saved: {reason}" + "Retry" + "Show". |
| 2 | Undo or confirmation line | 6 s after a verb that removed something from view or changed something out of sight (§8.2). Announced. | "Moved to trash · Undo", "Archived · Undo", "Marked as reviewed · Undo", "Added to Stoicism · Undo", "Made private · Undo", "Inserted in On Idleness · Show", "Couldn't rewrite this without changing its meaning." |
| 3 | Editing hint | While a note's text is being edited in place (§4.2). | "Ctrl+Enter to save · Esc to cancel" |
| 4 | Screen text | Otherwise. | Write: `Check` 13 px + "Saved" · "1,284 words" (tabular figures); "Saving…" only after 150 ms; with a selection "142 of 1,284 words". Common Book: 12 px `Spinner` (`#A5A3FF`) + "Researching 1 note" / "Researching 2 notes" / "Researching 3 notes" / "Researching notes" while notes are refined or researched (G14), "Rewriting this note…" during an on-demand rewrite; empty otherwise. Dialogue: "Saved" after each stored turn ("qwen3.5:9b is replying…" is announced to screen readers only). Settings: `Check` + "Changes are saved as you make them". |

**Right slot: the system.** Right-aligned. Highest priority first.

| # | Item | When | Copy |
|---|---|---|---|
| 1 | Local AI down | `HostState::{NotInstalled, Unreachable}` | "Local AI isn't running" + "Start" (= `retry_ollama`; never launches the Ollama app). Announced once. |
| 2 | Local AI starting | `HostState::{Probing, Starting}` for more than 150 ms | 12 px `Spinner` + "Starting local AI…" |
| 3 | Offline | `network.offline` | `IconName::CloudOff` 13 px + "Offline" |
| 4 | Single-model mode | R7 because the Primary model is not installed | "Dialogue on qwen3.5:4b until qwen3.5:9b is installed" |
| 5 | Background work held | R6 single-lane fallback is in force, a dialogue is active and background work is waiting | "Background work waits while you talk" |
| 6 | Info notice | For 8 s after an Info-level notice (§8.1) | the notice title, plus its action link |

### 2.5 Tabs and navigation

| Topic | Rule |
|---|---|
| Tab kinds | `TabState.kind` is `essay`, `book`, `entry` (a note opened as a full page), `dialogue` or `settings` (G16). `book` and `settings` are **singletons**: opening them again focuses the existing tab. The `book` tab stores its view, filter text, sort and selected note in `TabState.target` (JSON), so they survive a restart. |
| Persistence | Tabs persist in `session.json` (`SessionState.tabs`); closed tabs go on a 20-deep stack for `Ctrl+Shift+T`. |
| Empty workspace | When the last tab closes, the content panel shows a centred `Empty`: "Nothing open" and three buttons with their key-caps: New essay (`Ctrl+N`), Open… (`Ctrl+O`), Capture a thought (`Ctrl+J`). This is the one empty state with more than one action. No right panel, no status-bar screen text. |
| New essay | `new_doc(Some(library_dir), "Untitled")` creates `Untitled.md` (`Untitled 2.md`, … when taken) and opens it with the caret in the Title placeholder. Until the user renames the essay (⋯ → Rename…), each save renames the file to follow the Title paragraph (`rename_path`; the `DocId` is kept, `DocMoved` updates the tab). Welcome's "Start writing" does the same. |
| Unsaved and failed tabs | A tab shows the 6 px dot (§2.3) only when its essay has unsaved changes and autosave is off, or its last save failed. With autosave on, a normal pending save shows nothing on the tab. |
| Closing a tab | If the essay has unsaved changes and autosave is off: `open_alert_dialog` "Save changes to On Idleness?" with Save (primary) / Don't save / Cancel. A failed-save essay asks the same, with the reason under the title. |
| Quitting | Same question for each such essay, one dialog listing them ("Save changes to these essays?" with their titles, Save all / Don't save / Cancel). Then the window shows a centred, non-interactive overlay on the scrim: 14 px spinner + "Closing…" (DESIGN §6.4), with "Saving On Idleness…" under it while a save is still running. |
| File trashed or moved | `DocMoved { trashed: true }` closes the essay's tab (the text was saved first) and shows "Moved to trash · Undo" in the status bar (Undo = `move_path` back to the old folder). A plain move or rename updates the tab title and breadcrumb in place. |
| Opening from elsewhere | Files passed on the command line or forwarded by a second instance open as essay tabs and take focus. |

---

## 3. Shared components

### 3.1 Catalogue (every reusable element, its gpui-kit component, and where it was verified)

| UI element | gpui-kit 1.0 component | Verified at (gpui-component-1.0.0/src unless stated) | Notes / what to build |
|---|---|---|---|
| Window root, dialog and sheet layers | `component::Root` (= `base::Root`) | lib.rs:104 (re-export); gpui-base src/root.rs | `gpui_kit::open_window` wraps the view in `Root`. Dialogs, sheets and notifications are rendered as siblings after the app content ("window-level layers", root.rs `WindowStateLayers`), so key contexts set on the workspace element do not reach them (§9.3). |
| Open dialog / alert / sheet, notifications | `component::WindowExt::{open_dialog, open_alert_dialog, open_sheet_at, close_dialog, push_notification}` | window_ext.rs:13, :75, :101, :30, :123 | |
| Window options | `component::TitleBar::window_options()` | title_bar.rs:101 | Only the options; the bar itself is not used. |
| Drag and caption areas | `gpui::InteractiveElement::window_control_area`, `gpui::WindowControlArea` | gpui-0.3.0 src/elements/div.rs:1303, src/window.rs:767 | |
| Sidebar shell | Build `LibrarySidebar` + `NavRow` | — | §2.2 says why `component::sidebar::*` is not used. |
| Tabs (title strip) | `base::{Tabs, Tab}` styled by cb-ui-kit (`StudioTabs`) | gpui-base src/tabs.rs:243, :26 (`selected` :63, `accessibility_label` :73, `set_position` :80, `on_click` :86) | §2.3. |
| Pane switcher (inspector Related / Sources / Discuss) | `base::{Tabs, Tab}` styled as a segmented control (`SegmentedTabs`) | as above | Track `#17181C` + 1 px `#222329`, radius 7, 28 px; selected segment `#2A2B31`, `#ECECEF` 500; others `#9A9AA4`. `TabBar::segmented()` is not used: its selected segment is drawn in `tokens.background` (#131418), darker than the track, and no theme key changes it alone. |
| One-of-N choice ("Insert as") | `base::{RadioGroup, Radio}` styled as segments (`SegmentedRadio`) | gpui-base src/radio_group.rs:34, src/radio.rs:23 | `Role::RadioGroup` / `Role::RadioButton`; arrow keys move the selection. `ToggleGroup` is not used here: it exposes `Role::Toolbar` with pressed toggles. Studio track `#121317` + 1 px `#24252B`. |
| Breadcrumb | Build in `PageHeader`: `h_flex` of `Link` (parents, `#9A9AA4`) and `Label` (current, `#ECECEF` 500), separators `Icon::new(IconName::ChevronRight)` 12 px `#6E6E78` aria-hidden; the row has role navigation, name "Breadcrumb" | — | `component::breadcrumb` is not used: its separator is fixed to `muted_foreground` (#8C8C96). 13 px. |
| Icon button (28, 26, 30 px) | `component::button::Button::new(id).icon(..).tooltip(..).with_variant(ButtonVariant::Custom(..))` | button/button.rs:205 (`icon` :422, `tooltip` :428), `ButtonVariant::Custom` :173 | Explicit `.w(px(n)).h(px(n))` (instance style is refined last). Icon 16 px `#9A9AA4`; hover `#1A1B20` through `ButtonCustomVariant` (the ghost variant would hover at accent 50%, #191A26). Every icon-only button sets `.accessibility_label(..)` (the tooltip carries the chord as well). |
| Primary button | `Button::new(..).primary()` | button/button.rs:55 (`ButtonVariants::primary`) | 32 px (explicit `.h(px(32.))`), radius 7, padding 0 14 0 12, 12.5 px 500, `#5250D8` / white. |
| Secondary button | `Button::new(..)` with `ButtonVariant::Custom` | button/button.rs:161, :173 | 32 px, radius 7, 12.5 px `#ECECEF`. In the detail panel (on `#101115`): `#1A1B20` + 1 px `#2A2B31` (Studio-Book "Discuss"). In dialogs and Settings cards: `#1E1F24` + 1 px `#2C2D33` (Studio-History "Copy text", Studio-Settings "Change model…"). |
| Text-and-caret menu button ("Normal text ▾", "Insert ▾", "100% ▾", "List ▾", "Socratic ▾") and text menu button without caret ("Newest") | `Button` + `component::menu::DropdownMenu::dropdown_menu` | menu/dropdown_menu.rs:12 (`dropdown_menu` :14); `Button::dropdown_caret` button.rs:563 | Menus are `component::menu::PopupMenu` (menu/popup_menu.rs:344): `menu`, `menu_with_check` (:656), `menu_element_with_check` (:716), `separator` (:773), `submenu` (:787). Shortcuts are shown automatically from the bound action. |
| Toggle button (Bold etc.) | `component::button::Toggle::new(id).icon(..).checked(bool).tooltip(..)` | button/toggle.rs:39 (`checked` :114, `on_click` :122) | Explicit `.w(px(30.)).h(px(30.))` (`Size::Size(px(30.))` would fall into Toggle's Medium branch). Pressed: per instance `.when(on, \|t\| t.bg(pressed_toggle).text_color(highlight_text))` (`Toggle` is Styled, toggle.rs:165). Hover uses the theme `accent` (#1F1F35); Toggle is not `InteractiveElement`, so this is accepted. |
| Toolbar with roving focus | `component::toolbar::{Toolbar, ToolbarGroup}` (= `base::Toolbar`) | toolbar.rs:158, :45; gpui-base src/toolbar.rs:42 | `Toolbar::child` imposes its `Size` on each control, so every control also sets its explicit 30 px size. Menus attach through `DropdownMenu` on a `Button`. |
| Separator | `component::separator::Separator::vertical()` | separator.rs:17 | 1 x 18 px `#26272D`, margin 0 6. |
| Key-cap | `component::kbd::Kbd::binding_for_action(..)` (`Kbd::label` only where no action exists) | kbd.rs:75, :41; Styled at kbd.rs:266 | Per instance: 11 px 500 `#8C8C96`, 1 px `#26272D`, fill `#141519`, radius 4, padding 0 5 (the kit default uses the `muted` tokens). |
| Tooltip | `component::tooltip::Tooltip` (via `Button::tooltip`, `tooltip_with_action`) | tooltip.rs:40; button.rs:451 | Delay 500 ms; shows label + key-cap. |
| Text input | `component::input::Input` over `InputState` | input/input.rs:224; `InputState` re-exported from gpui-base (input/mod.rs) | Single line. Placeholder via `InputState::placeholder` (gpui-base src/input/base/state.rs:1214). Enter arrives as `InputEvent::PressEnter { secondary, .. }` (it also carries shift). |
| Multi-line input | `component::input::Textarea` over `TextareaState` | input/textarea.rs:14; `auto_grow` gpui-base state.rs:16188; `submit_on_enter` :1643 | Capture, composer, in-place note editing. |
| List with keyboard selection | `component::list::{List, ListState, ListDelegate, ListItem, ListEvent}` | list/list.rs:881, :85; list/delegate.rs:13; list/list_item.rs:27 | `ListDelegate::render_section_header` for group headers; `has_more`/`load_more` for paging. |
| Popup menu / context menu | `component::menu::{PopupMenu, ContextMenuExt}` | menu/popup_menu.rs:344; menu/context_menu.rs:60 | |
| Popover anchored to an element | `component::popover::Popover` | popover.rs:111 (`anchor` :167, `content` :267) | Tag editor, folio picker, missing-file popover, link popover. |
| Popover anchored to a point (caret) | Build `CaretPopover` from `gpui::deferred` + `gpui::anchored().position(point)` + `base::FocusTrapElement` | gpui-0.3.0 src/elements/anchored.rs:39, :59; deferred.rs:7; gpui-base src/focus_trap.rs:14 | Insert (§4.6), `[[` completion. Clamped to the window; may overlap the right panel; never resizes or moves anything. |
| Dialog | `component::dialog::Dialog` + `DialogEntrance` | dialog/dialog.rs:336 (`w` :552, `margin_top` :535, `centered` :542, `close_button` :529, `overlay` :572, `entrance` :596); dialog/entrance.rs:14 | Dialog is Styled (dialog.rs:651): set `.bg(#17181C)`, radius 12. Overlay colour = theme `overlay` (scrim). |
| Command palette | `component::command::{Command, CommandState, CommandGroup, CommandItem}` | command/command.rs:64, state.rs:158, item.rs:203, item.rs:9 | §4.5. |
| Switch | `component::switch::Switch` with `Size::Medium` | switch.rs:17; sizes switch.rs:207–209 | 36 x 20, thumb 16, track on `#5250D8`, off `#2A2B31`. (The kit offers 28 x 16, 36 x 20 and 44 x 24 only; Medium keeps a comfortable target.) |
| Checkbox | `component::checkbox::Checkbox` | checkbox.rs | Keep insights rows, "Remember my answer". |
| Progress bar | `component::progress::Progress` | progress/progress.rs:15 | 4 px, track `#26272E`, fill `#7B79FF`, radius 2. |
| Spinner | `component::spinner::Spinner` | spinner.rs:10 | 11–14 px, `#A5A3FF` (Studio-Book "Finding more"). Only after 150 ms. |
| Steps | `component::stepper::{Stepper, StepperItem}` | stepper/stepper.rs:15, item.rs:15 | Welcome rail (vertical); visual fit to be checked, fallback Build `StepsRail`. |
| Tag (note tags in the detail panel only) | `component::tag::Tag` | tag.rs:133 | 11.5 px `#A6A6B0` on `#1A1B20`, radius 5, padding 0 7, height 20. Clickable (filters the list by that tag). |
| Collapsible section | `component::collapsible::Collapsible` | collapsible.rs:11 | Dialogue seed, Settings cards, thinking block, "More from this dialogue", error Details. |
| Empty state | `component::empty::{Empty, EmptyTitle, EmptyDescription, EmptyContent}` | empty.rs:14 | Restyled: no media, 13 px text, one action. |
| Skeleton | `component::skeleton::Skeleton` | skeleton.rs:10 | `#1A1B20`. |
| Chat transcript | `component::message_scroller::{MessageScroller, MessageScrollerState}` + `component::message::Message` | message_scroller.rs:372, :23 (`with_bottom_fade` :490); message.rs:78 | Follows the tail; `jump_button`. The 24 px top fade is a cb-ui-kit gradient overlay (absolutely positioned, `#131418` → transparent); the kit offers a bottom fade only. |
| Streaming prose | `component::text::TextView` over `TextViewState` with `TextViewMotion::with_stream_fade` | text/compat.rs:40; gpui-base src/text/state.rs (`push_str` :426, `motion` :436), src/text/stream_fade.rs:46 | `selectable(true)`. |
| Marker row (status line in a transcript) | `component::marker::Marker` | marker.rs:61 | "Loading qwen3.5:9b…" and the other rows of §4.7. |
| Live region | `component::live_region::LiveRegion` | live_region.rs:40 | Announces Kept, Restored, undo lines, streaming done. |
| Notification | `component::notification::Notification` | notification.rs:114 | Failed save and errors that need a decision only (§8.1). |
| Inline alert | `component::alert::Alert` | alert.rs:62 | Restyled quiet: no fill, 13 px text, icon in status colour; CoreError.detail behind a "Details" `Collapsible`. |
| Settings shell | `component::setting::{Settings, SettingPage, SettingGroup, SettingItem}` | setting/settings.rs:39, page.rs:27, group.rs:18, item.rs:53 | §4.8; custom cards via `SettingItem::render`. |
| Scroll container | `component::scroll::Scrollable` / `ScrollableElement` | scroll/scrollable.rs:69 | Overlay scrollbars (theme `scrollbar.*`). |
| Icons | `component::Icon` + cb-ui-kit `CbAssets` | icon.rs:146; gpui-kit-assets assets/icons/*.svg | §3.3. |
| Disabled but focusable | `base::A11yDisabledExt` on an enabled control whose handler checks the reason | gpui-base src/a11y_disabled.rs | For every "disabled with a reason" control (§11): it stays in the tab order, announces "dimmed", and shows its reason in the tooltip on hover or focus. |
| Reduced motion | `base::{set_reduce_motion_preference, apply_system_reduce_motion, ReduceMotionPreference}` | gpui-base src/reduce_motion.rs:111, :68, :85 | §10. |
| Fonts | `gpui::TextSystem::add_fonts` | gpui-0.3.0 src/text_system.rs:304 | §3.4. |
| Clipboard copy | `gpui::ClipboardItem` via `App::write_to_clipboard`; `component::clipboard::Clipboard` for a copy button | clipboard.rs:16 | Version history "Copy text", message Copy. |

### 3.2 Components cb-ui-kit builds (no gpui-kit equivalent)

| Name | Purpose | Built from |
|---|---|---|
| `LibrarySidebar`, `NavRow` | Sidebar shell and its rows (§2.2) | `v_flex`, `div().id()`, `Icon`, `Label`, `base::motion` for the collapse |
| `TitleStrip`, `StudioTabs`, `CaptionButtons` | 40 px strip with tabs and Windows caption buttons (§2.3) | `div` + `window_control_area`, `base::Tabs`, Segoe Fluent Icons glyphs |
| `SearchTrigger` | Sidebar "Search or run a command…" field | `Button` (Custom variant) + `Kbd::binding_for_action` |
| `PageHeader` | 44 px header: breadcrumb + icon actions | `h_flex`, `Link`, `Label`, `Icon`, `Button` |
| `SegmentedTabs`, `SegmentedRadio` | Segmented pane switcher; segmented one-of-N choice | `base::Tabs`; `base::RadioGroup` |
| `FormatToolbar` | §5 | `Toolbar`, `ToolbarGroup`, `Toggle`, `Button`, `DropdownMenu`, `Separator` |
| `FindBar` | Find and replace under the toolbar (§4.1) | `Input`, `Button`, `Toggle` |
| `RightPanel` | Inspector / detail / context panel frame (width, rule, show/hide animation) | `v_flex` + `base::motion::transition` |
| `NoteRow` | One-line note row: kind icon, text (serif italic for quotes, "— Author" suffix), relative date, selection indicator | `ListItem` children |
| `NoteDetail` | Detail panel body (§4.2), including in-place editing | `Scrollable`, `Textarea`, `Tag`, `Button`, `Link` |
| `TagEditor`, `FolioPicker` | Tag and folio popovers (§4.2) | `Popover`, `Input`, `List`, `Tag` |
| `CaretPopover` | Popover at a point, focus-trapped | `deferred`, `anchored`, `FocusTrapElement` |
| `KeptPill` | 40 px "✓ Kept · Thought" confirmation | `deferred` + `anchored`, popover shadow, `LiveRegion` |
| `StatusSlots` | The two status-bar slots with priorities and timers (§2.4, §8.2) | `StatusBar`, `LiveRegion` |
| `PhaseStrip` | Dialogue phases "✓ Terms — ● Counterexamples — Consequences — Recap" | `h_flex` of `Label`s and `Icon::Check`; `Stepper` is too heavy |
| `ModelCard` | Settings model card (collapsed/expanded) | `Collapsible`, `Switch`, `Button`, `Progress` |
| `StatusDot` | 6 px status dot with screen-reader text | `div` |
| `TopFade` | 24 px gradient overlay at the top of a scrolling transcript | absolutely positioned `div` with a linear gradient |
| `DelayedLoading` | Shows a loading state only after 150 ms | timer task |
| `relative_date` (function) | "2m ago", "3h ago", "Yesterday", "Sun", "Dec 10" | cb-ui-screens (`lib.rs`) |

### 3.3 Icons

**Set.** Every icon is a Lucide shape from gpui-kit-assets 1.0.0 `assets/icons/` (all names below were checked to exist): `FileText`, `BookOpen`, `MessagesSquare` (dialogue tabs and destination), `MessageCircle` (Discuss), `PenLine` (Original in Version history), `Pencil` (Edit), `Sparkles` (AI rewrite in Version history; model rows in Welcome and Settings), `Search`, `Plus`, `Settings`, `PanelLeft`, `PanelRight`, `Maximize` (focus mode), `Maximize2` (open as full page), `Share` (export), `Ellipsis`, `ChevronDown`, `ChevronUp`, `ChevronRight`, `X`, `Check`, `Undo2`, `Redo2`, `Bold`, `Italic`, `Underline`, `Strikethrough`, `Link`, `List`, `ListOrdered`, `ListChecks`, `Quote` (block quote button, quote notes), `TextQuote` (excerpts), `Lightbulb` (thoughts), `CircleQuestionMark` (questions), `Eye` (observations), `Gem` (insights), `BookMarked` (references), `Lock` (private), `Archive`, `ArchiveRestore`, `Trash`, `Tag`, `FolderPlus`, `ArrowRight`, `ArrowUpDown` (sort), `ListFilter` (view), `CornerDownLeft` (insert), `Copy`, `RotateCcw` (restore), `BookmarkPlus` (keep), `Globe`, `GraduationCap`, `Cpu`, `Shield`, `Info`, `TriangleAlert`, `CircleAlert`, `Download`, `RefreshCw`, `CirclePause`, `CircleCheck`, `LoaderCircle`, `Square` (Stop), `Inbox`, `Folder`, `CloudOff`, `ExternalLink`, `ThumbsDown` (not relevant), `Minus` (divider), `ZoomIn`, `Image`, `Table`. (`circle-help` and `trash-2` do not exist in Lucide 1.43; use `circle-question-mark` and `trash`.)

**Stroke.** The mockups draw every icon with a **1.5 px on-screen stroke** at every size (`stroke-width: 1.5` with `vector-effect: non-scaling-stroke`). The Lucide files ship with `stroke-width="2"` in a 24-unit viewBox (1,825 of 1,830 files), gpui's `svg()` recolours but cannot change stroke width, and usvg 0.49 (which gpui uses) does not implement `non-scaling-stroke` (checked: no match in its sources), so the stroke scales with the icon size. cb-ui-kit therefore has a `build.rs` that copies exactly the icons above from gpui-kit-assets and writes one variant per nominal size with `stroke-width = 1.5 × 24 / size`: 12 px → 3.0, 13 px → 2.77, 14 px → 2.57, 15 px → 2.4, 16 px → 2.25 (17 px uses the 16 px file). `CbAssets` serves them (as `icons/s{size}/{name}.svg`) ahead of `gpui_kit::assets::Assets`, and `cb_ui_kit::icon(name, size)` picks the file. A unit test asserts that every icon name used by a UI crate resolves to non-empty bytes for each size it is used at. (Rewriting the files to `stroke-width="1.5"` would render 1.0 px at 16 px and look fainter than the approved boards.)

### 3.4 Theme, metrics and fonts

- **Installing the theme.** `cb_ui_kit::theme::install(cx)` runs after `gpui_kit::init`: parse `assets/themes/studio-dark.json` (`include_str!`) as `ThemeSet`, add it to `ThemeRegistry`, set `Theme::global_mut(cx).dark_theme = Rc::new(config)` and call `Theme::change(ThemeMode::Dark, None, cx)` (theme/mod.rs:419), which applies the config, syncs the semantic tokens and projects the base theme. `gpui_kit::init` starts in Light mode and `load_themes_from_str` ignores `is_default`, so this step is required. `Theme::sync_system_appearance` is never called (it would switch to Default Light). `Theme::apply_config` is never called directly through `global_mut` (it skips the token sync, so `base::` components would keep stale colours).
- **Metrics.** The theme's `font.size` is 16 × `ui.ui_scale`, so the rem stays 16 at 100% Interface size. The app's root element sets `.text_size(px(13. * scale))` and `.font_family("Inter")`. Dialogs, sheets and notifications are rendered by `Root` outside the app's element tree (§3.1) and would inherit the default 1 rem (16 px), so cb-ui-kit's dialog, sheet and notification helpers set the same text size on their content root. cb-ui-kit's `tokens` module exposes every size of studio-tokens.json as a function of the Interface size (`tokens::px(13.)` = 13 × scale), and every Studio element sets its size, height, padding and text size explicitly. Kit components keep their own rem-based internals (for example a `Textarea`'s padding) unless §3.1 says otherwise. A cb-ui-kit test asserts `Theme::font_size == 16 × ui_scale` after `install`.
- **Chrome offsets.** cb-ui-kit sets `Theme::global_mut(cx).sheet.margin_top = px(40.)` and `.notification.margins.top = px(56.)` (sheet.rs:46, notification.rs:570), because the kit assumes a 34 px title bar.
- **Fonts.** Inter (UI; 400, 500, 600), Source Serif 4 (prose; 400, 600, italic 400) and Cascadia Mono (code) are bundled (SIL OFL) in cb-ui-kit's assets and registered with `cx.text_system().add_fonts(..)` before the theme is applied. None of them ships with Windows (Cascadia Mono comes with Windows Terminal, not with the OS), and gpui falls back silently, so bundling is required. Fallbacks, in order: Segoe UI Variable Text, Segoe UI (UI); Georgia (prose); Consolas (code).
- **High contrast.** See §11.

---

## 4. Screens

Each screen lists: reference mockup, layout, components, what is shown by default and what only on selection, states, interactions and keys, and the CoreApi calls (gaps are named G1–G28; they were listed in `studio-api-gaps.md`, removed since, in git at `516cf9c`).

### 4.1 Write (essay) — `Studio-Write.dc.html`

**Layout.** Sidebar (Essays active, current essay as sub-row) | title strip (tabs) | content panel: page header, formatting toolbar (§5), page, inspector 320 | status bar.

**Page header.** Breadcrumb "Essays › On Idleness" (parent opens the palette scoped to essays). Right: Focus mode (`Maximize`, `Ctrl+Shift+Enter`), Export (`Share`; menu: Markdown, Word document, HTML, Print…), More actions (`Ellipsis`; menu: Rename…, Move to…, Reveal in Explorer, Snapshots…, Notes used here, Show inspector/Hide inspector, Copy as Markdown, separator, Move to trash, Open trash folder). When the inspector is hidden a `PanelRight` "Show inspector" button appears here (Studio-Insert shows it). "Notes used here" opens Common Book filtered to the essay's implicit folio (`collection: CollectionRef::Id(folio of this doc)`). "Move to trash" calls `trash_path`, closes the tab and shows "Moved to trash · Undo" (§2.5).

**Page.** Prose column 640 px centred, padding 48. Title (36/44 serif 600), then the meta line "Draft · Edited 2 minutes ago" (12.5 px Inter `#8C8C96`; UI chrome, not part of the document), then the document. Styles in §5.3. Caret 2 x 21 px `#A5A3FF`, radius 1. Selection `#5250D859`. Spelling errors: 1 px dotted underline `#E5534B` at 70% (no squiggle). The editor component and its behaviour are specified in richtext-editor.md.

**How special inline content looks** (richtext-editor.md owns the behaviour; this is the painting):
- **Citations** (`[@key]` atoms): never show the key. An atom that ends a quote's attribution line (what `format_insert(BlockQuote)` produces) paints nothing: the attribution already names the source, as in the approved board's "— Seneca, *Moral Letters* 13". Any other citation atom paints its short form in the user's cite style ("(Graver 2007)") in `#9A9AA4`, no fill, no border. Hovering or focusing an atom shows a tooltip from `resolve_cite_key` ("Seneca, *Moral Letters to Lucilius* 13 · Open note"); the key itself appears only there, in 12 px mono. An unknown key paints "(source missing)" in `#D9A441`.
- **Footnotes** (P1): a superscript number in `#A5A3FF`; the definitions render at the end under a thin rule.
- **Links**: `#A5A3FF`, underline on hover; `cb://entry/…` links look the same.

**Find bar** (`Ctrl+F`, `Ctrl+H`). A 36 px bar under the toolbar (`#131418`, bottom rule `#1F2026`, padding 0 12), pushing the page down: find field (240 px, `#17181C`, 1 px `#24252B`, radius 7), match position "3 of 12" (12 px `#8C8C96`, tabular; "No matches" in `#8C8C96`), Previous / Next (`ChevronUp` / `ChevronDown`, 26 px), Match case and Whole word toggles (`Toggle`, 26 px, labelled "Aa" and "ab|"), and Close (`X`). `Ctrl+H` adds a second row with the replace field, "Replace" and "Replace all" (secondary buttons, 28 px). The toolbar's Find button shows pressed while the bar is open. Matches paint with the editor's Search decoration (`#5250D840`; current match `#5250D880`).

**Link popover** (`Ctrl+K` or the Link button). A `Popover` (popover surface, 360 px) anchored under the selection: "Address" `Input` (placeholder "Paste or type a link"), and for an existing link "Remove link" and "Open". Enter applies (`SetLink`), Esc closes and returns to the caret. With no selection the popover also has a "Text to show" field.

**`[[` completion.** A `CaretPopover` 420 px wide under the caret: up to 6 notes (kind icon + one line, quotes serif italic), filtered as the user types (`complete_titles`); Enter or click inserts the link, Esc closes and leaves the typed text. With no match: "No notes match "…"."

**Inspector (320).** Shown by default on wide windows; hidden with its button or `Ctrl+Shift+\`; the choice persists per window. Opening the Insert popover never changes it.
- Header (44 px): `SegmentedTabs` **Related | Sources | Discuss** (selected `#2A2B31`) and Hide inspector (`PanelRight`).
- **Related** (default): label "Related to *{current section heading}*" (12 px `#8C8C96`, heading in `#C4C4CC`; "Related to *this passage*" when the essay has no headings); up to 4 notes for the paragraph the caret rests in (1.2 s dwell, paragraph of 12+ words), each as kind icon + text (13 px `#DCDCE1`; quotes serif italic 15/22 + author line 12 px). **Hover or keyboard focus** on a note reveals two ghost chips, Insert (`CornerDownLeft`) and Discuss (`MessageCircle`); nothing else is shown per note. Footer link "More in Common Book →" opens Common Book filtered by the section's key terms. Insert from here inserts at this essay's stored caret: the text appears on the page, so no status line.
- **Sources**: scholarly sources for the current section (title 13/500 `#ECECEF`, one byline line 12 px `#8C8C96` "Graver · 2007 · Book"); each row on hover or focus: Cite (inserts a citation at the stored caret; G15; hidden until G15 exists), Open (`ExternalLink`), Not relevant (`ThumbsDown`; hides the row for this section). A "Find sources for this section" button when nothing has been searched yet (explicit action, R2).
- **Discuss**: a compact composer "Ask about this section…" that starts a dialogue seeded with the section (`start_dialogue` with `Seed::Selection`) in the recommended mode and opens it in a new tab; below it the 3 most recent dialogues about this essay (G7). Hovering or focusing the composer for 300 ms sends `prewarm(Primary)`.
- Components: `RightPanel`, `SegmentedTabs`, plain `v_flex` of `NoteRow`, ghost `Button` chips.

**Default vs on selection.** Default: the document, the toolbar, the inspector's Related list (text only). On hover/focus of a related note: Insert/Discuss. Selecting text in the essay shows nothing extra (no floating toolbar); `Ctrl+D` discusses it, `Ctrl+Shift+J` captures it as an excerpt.

**Attention and prewarm** (DESIGN §6.2 R2/R2a and "Preload on intent"). The essay view calls `set_attention(Attention::Writing)` on edits (debounced 2 s) and `set_attention(Attention::Idle)` after 60 s without input. `prewarm(ModelRole::Primary)` is sent after 300 ms of hover or keyboard focus on any Discuss control (inspector chips, the Discuss segment, the detail panel's Discuss button), on `Ctrl+D`, on opening the mode menu and on opening Capture. Prewarm is fire-and-forget and never asks a question (DESIGN §6.2).

**States.**
| State | Shown |
|---|---|
| New empty essay | Title placeholder "Title" (`#8C8C96` at Title size), body placeholder "Start writing" (Normal); inspector Related shows "Related notes appear here as you write." |
| Loading the file | Nothing for 150 ms, then 6 `Skeleton` lines in the prose column. |
| Load error | Inline `Alert` in the page: "Couldn't open {file name}. {reason}" + Retry + Open another… |
| Read-only (not UTF-8) | Quiet bar under the toolbar: "This file isn't UTF-8, so it opened read-only to protect it." + "Save a UTF-8 copy…"; toolbar disabled; Insert and `[[` disabled with the reason "This file is read-only". |
| Saving / saved / failed | Status bar (§2.4). |
| Related loading | Nothing until results arrive (no spinner: the list is a suggestion, not a request). |
| Related unavailable (model not running) | Falls back silently to keyword matches; if none: the empty text. |
| Sources: not searched | "Find sources for this section" (secondary button). |
| Sources: searching | After 150 ms, 12 px spinner + "Looking for sources…"; rows appear as they arrive, each below the previous (no reordering while streaming). |
| Sources: none found | "No sources found for this section." |
| Sources: offline | "Sources are paused while you work offline." The button is disabled-focusable with that reason. |
| Sources: error | "Couldn't reach the sources." + Try again. |
| Discuss: no dialogues about this essay | The composer only (no list, no empty text). |
| Discuss: local AI not running | Composer disabled-focusable; under it "Local AI isn't running." + Start. |
| External change on disk | `open_alert_dialog`: "{file} changed on disk." Reload / Keep mine. (No Compare: there is no diff view.) |
| Recovery after a crash | One "Recovered text" dialog for all documents (§4.11). |

**Interactions and keys.** Toolbar §5; `Ctrl+;` Insert (§4.6); `Ctrl+D` discuss selection; `Ctrl+J` capture (selection prefilled as an excerpt with `Ctrl+Shift+J`); `Ctrl+.` (also `Shift+F10` and the Menu key) writing actions menu at the caret (Save to Common Book, Discuss, Find sources; Critique is P1); `[[` note-link completion; `Ctrl+F` / `Ctrl+H` find and replace. Full list in §9.

**API.** `open_doc`, `save_doc`, `check_external_change`, `recovery_items`/`resolve_recovery`, `suggest_for_passage(doc, passage)` (Related), `find_sources_for_text` (Sources), `format_insert` + `record_insertion` (Insert chips), `start_dialogue` (Discuss), `resolve_cite_key` (citation hover), `complete_titles` (`[[`), `snapshots`/`snapshot_text`, `export_doc`, `print_doc`, `trash_path`/`move_path` (trash and undo), `set_attention`, `prewarm`. Recent essays for the sidebar: `recent_docs(3)`. Word count: computed by the editor. Gaps: the "Draft" status in the meta line (G12; omitted until available), citing a source found for a section (G15), dialogues about this essay (G7), "Edited 2 minutes ago" formatting (G9).

### 4.2 Common Book — `Studio-Book.dc.html`

**Layout.** Sidebar (Common Book active with its views) | content panel: page header with filter, the note list, detail panel 360 | status bar.

**Page header (44).** Breadcrumb "Common Book › All notes" (the view name). Right: filter field "Search or filter notes…" (300 x 30, `#17181C`, 1 px `#24252B`, radius 7, `Search` icon; `Input`); view button "List ▾" (`List` icon, caret; menu: **List** (checked; the only layout in v1), separator, **Archived**, **Trash**); sort button "Newest" (`ArrowUpDown` icon, **no caret**; menu with check: Newest, Oldest, Recently opened, A to Z; "Best match" appears and is selected only while filter text is present). Both buttons are 28 px, 12.5 px `#B4B4BD`.

**List (default view).** Groups by creation date: **Today**, **This week**, **Earlier** (group header 12 px 500 `#8C8C96`, padding 18 20 6; a group with no notes is not shown). One row per note, 44 px, inset 8, padding 0 12, radius 7, gap 12:
- kind icon 15 px `#8C8C96` (`Lightbulb` thought, `Quote` quote, `CircleQuestionMark` question, `TextQuote` excerpt, `Eye` observation, `Gem` insight, `BookMarked` reference);
- the note text on **one line**, truncated with an ellipsis (13.5 px `#D4D4DA`; quotes in serif italic 15 px `#DCDCE1` followed by "— Seneca" 12.5 px `#8C8C96` Inter);
- relative date right-aligned, 12 px `#8C8C96`, tabular ("2m ago", "3h ago", "Yesterday", "Sun", "Dec 10"; G9).
- **Selected row:** fill `#1D1D31`, text `#F2F2F4`, icon `#A6A6B0`, date `#9A9AA4`, and a 3 x 16 px `#7B79FF` indicator (radius 2) at the row's left edge, vertically centred (4.7:1 against the fill, so the selection is visible without colour perception of the fill; §11). Hover `#1A1B20`. Keyboard focus adds the 2 px focus ring.
- Nothing else: no tags, sources, status, pins or counts (R2, R3).
- Accessible name of a row: "{Kind}, {author, if any}, {relative date}: {text}" ("Quote, Seneca, yesterday: We suffer more often in imagination than in reality.").
- Component: `List` over `ListState<NoteListDelegate>` with `searchable(false)` (the header owns the filter so the list can take single-key verbs), `render_section_header` for groups, `NoteRow` items, `has_more`/`load_more` pages of 100. There is no Table view in v1 (§12).
- After a note leaves the current view (archive, trash, mark reviewed in the Inbox, a filter no longer matching after an edit), the selection moves to the next row (or the previous one at the end), and the detail panel follows.

**Detail panel (360), shown for the selected note.**
- Header (44, padding 0 10 0 20): kind icon 14 px `#9A9AA4` + kind name (12.5 px `#B4B4BD`) + "· Today, 10:42" (`#8C8C96`); when the note is private, `Lock` 12 px + "Private" (12.5 px `#9A9AA4`) after the date. Right: Open as full page (`Maximize2`), More actions (`Ellipsis`).
- Headline: the note's current text (serif 19/28 `#F2F2F4`, letter-spacing -0.003em; quotes italic with the attribution line under it in 14.5 px `#9A9AA4`). The current text is defined by core (`EntryVersionView.is_current`, G1): for thoughts, questions, observations and insights, the faithful rewrite when one exists, else the original; **for quotes and excerpts, always the original quotation**. There is never a second text or a diff (R4). **Double-click** starts editing.
- Gloss (quotes and excerpts only, when one exists): one muted line under the attribution, 12.5 px `#9A9AA4`: "In other words: {gloss}". It is not a version and is never listed in Version history (G1).
- Tags: up to 5 `Tag`s, then nothing (no "+3"); hidden when the note has none. Clicking a tag filters the list by it (`#tag` in the filter field).
- Near-duplicate (only when core reports one, `EntryDetail.near_duplicates`): one line under the tags, 12.5 px `#9A9AA4`: "Looks like **a note from Dec 10**" (link: selects that note) " · Merge · Keep both" (links `#A5A3FF`). Keep both = `resolve_duplicate(merge: false)` (links them) and the line disappears; Merge asks first (`open_alert_dialog` "Merge with the note from Dec 10?" Merge / Cancel), then `resolve_duplicate(merge: true)`. Nothing appears in list rows.
- Actions: primary "Insert in essay" (`CornerDownLeft`) and secondary "Discuss" (`MessageCircle`). Insert goes to the **most recently focused essay tab** at its stored caret, in the default format for the kind (quote and excerpt: block quote; other kinds: own words), and its tooltip names it: "Insert in On Idleness (I)". With no essay open it is disabled-focusable with the reason "Open an essay first". Shift+click, Alt+click, `Shift+I` or the button's context menu open a small menu to choose the format first ("Insert as quote", "Insert as citation", "Insert as link"; for own notes "Insert as text", "Insert as citation", "Insert as link"). After inserting, the status bar says "Inserted in On Idleness · Show" (Show focuses that tab and flashes the inserted block `#5250D833` for 600 ms; `Ctrl+Z` in the essay undoes it).
- **Sources** (rule above, label 12 px 500 `#9A9AA4`): up to 3 sources, each title (13/500 `#ECECEF`, link) + one byline line (12 px `#8C8C96`, e.g. "Sirois & Pychyl · 2013 · Article"); "Finding more" with an 11 px `#A5A3FF` spinner at the right of the label while the search runs; "Show all sources" link only when there are more than 3. Hover or focus on a source: Cite, Open, Not relevant (`set_resource_state(.., Dismissed)`; the row disappears). The section is hidden when there are no sources and nothing is running, except for the one-line explanations under States.
- **Related** (rule above, label as Sources): up to 3 related notes (kind icon 14 px `#8C8C96` + text 12.5/19 `#D4D4DA`); hidden when there are none.
- Attribution caution (quotes only, when sources say it is misattributed or disputed): one line under the headline in `#D9A441` "Often attributed to Seneca; the attribution is disputed." + "Why?" link that scrolls to Sources. This is the only provenance shown by default.
- More actions menu: Edit text (`E`), Change kind ▸ (Thought, Quote, Question, Excerpt, Observation, Insight, Reference; checked = current; `patch_entry { kind }`), Rewrite ▸ (Again, Concise, Formal, Aphorism, Expand; not shown for quotes and excerpts), Version history…, separator, Edit tags… (`T`), Add to folio… (`C`), Make private / Make public (`P`), Mark as reviewed (`M`; Inbox notes only), separator, Find more sources (`R`), Copy text, separator, Archive (`A`), Move to trash (`Del`). The menu has no other provenance or debugging items.

**Editing a note** (⋯ → Edit text, `E` in the list, or double-click on the headline). The headline turns into an in-place `Textarea` with the same font, size, line height, padding and colour and no border change, so nothing moves; the caret goes to the end; the status bar's left slot shows "Ctrl+Enter to save · Esc to cancel". For quotes the attribution line becomes an `Input` in the same edit (Tab moves to it). `Ctrl+Enter` saves: the text through `edit_text` (G23: appends a user-authored original version and makes it current, so an automatic rewrite never replaces what the user just typed), the attribution through `patch_entry { user_source }`. Selecting another note or moving focus away also saves (as renaming in Explorer does); `Esc` cancels and restores the text. Saving shows nothing for 150 ms, then "Saving…" in the status bar. A failed save keeps the field open with the text and adds one line under it in `#E5534B`: "Couldn't save: {reason}. Your text is still here." The previous text stays available in Version history ("Your edit" / "AI rewrite" / "Original").

**Rewriting on request** (⋯ → Rewrite ▸; thoughts, questions, observations, insights and references only). Calls `refine(id, style)` (Again = Clarify, forced). While it runs the status bar says "Rewriting this note…". When the result passes the faithfulness gate it becomes the current text (120 ms cross-fade; if the new text is taller or shorter, the headline's height animates over 120 ms, so the panel below slides rather than jumps). If it is flagged or rejected, the text does not change and the status bar says "Couldn't rewrite this without changing its meaning." for 6 s; a flagged result is kept and listed in Version history as "AI rewrite (not used)".

**Undo.** `Ctrl+Z` in the list or the detail panel undoes the last verb with its inverse call (§8.2). One level; it stays available until the next verb.

**Tags** (`T`, ⋯ → Edit tags…). `TagEditor`: a `Popover` (280 px) anchored under the tag row (under the headline when there are no tags): the note's tags as `Tag` chips with an `X` each, and an `Input` "Add a tag…" with completion from existing tags (G22, no counts). Enter adds (`patch_entry { tags_add }`), the chip's X or Backspace in the empty field removes (`tags_remove`), Esc closes.

**Folios** (`C`, ⋯ → Add to folio…). `FolioPicker`: a `Popover` (280 px) anchored to the ⋯ button (to the row for `C`): an `Input` "Find or create a folio…", the manual folios (checked when the note is in it; choosing a checked folio removes the note), and "New folio…" at the end (Enter with a new name creates it with `create_collection(Manual)` and adds the note). Adding shows "Added to Stoicism · Undo".

**Views.** Sidebar sub-rows: All notes (`EntryQuery` default), Inbox (`inbox: true`), Quotes / Thoughts / Questions (`kinds`), Folios › {name} (`collection`). View menu: Archived (`archived: Visibility::Only`), Trash (`trashed: Visibility::Only`). Filter text uses the existing query grammar (`kind:`, `#tag`, `author:`, `in:`, `is:`) parsed by `cb_text::query::parse_query`; structured parts are shown as quiet inline tokens inside the field, never as a facet panel with counts (`facets()` is never called, §13.3).
- **Inbox.** Rows carry no marker; the sidebar dot disappears when the Inbox is empty. A note leaves the Inbox when the user acts on it (edit, tag, folio, insert, private, restore a version, archive) or marks it reviewed (`M`, ⋯ → Mark as reviewed, `patch_entry { reviewed: Some(true) }`; or the Inbox sub-row's context menu → Mark all as reviewed, `mark_inbox_reviewed`, G26). Reading a note does not mark it reviewed. Marking shows "Marked as reviewed · Undo".
- **Archived and Trash.** Breadcrumb "Common Book › Archived" / "› Trash". The selected note's primary button is **Restore** (`ArchiveRestore`; Archived: `patch_entry { archived: Some(false) }`; Trash: `delete_entry(Restore)`, G21) instead of Insert in essay, and in Trash one line under the headline, 12.5 px `#8C8C96`: "Deleted for good after Jan 15" (G21). Restoring removes the row from the view and shows nothing else (the note is back in its views).

**Full page (Open as full page).** Opens the note in an `entry` tab: the same content as the detail panel at a 640 px measure, plus collapsed sections (`Collapsible`, closed by default): Used in (essays), Dialogues (dialogues seeded with this note, G20), Sent to the internet. Nothing else.

**States.**
| State | Shown |
|---|---|
| Empty book | `Empty` centred in the list: "Your Common Book is empty." / "Press Ctrl+J to capture a thought, a quote or a question. It is refined and researched quietly here." No detail panel. |
| Empty view or filter | "No notes match "stoic"." + "Clear filter". Inbox empty: "You're all caught up." Archived empty: "Nothing archived." Trash empty: "Trash is empty." Empty folio: "This folio is empty." / "Select a note and press C to add it here." |
| Loading list | After 150 ms, 8 skeleton rows. |
| Database error | Inline `Alert`: "Can't read your notes right now. They are safe on disk." + Retry + Show logs. |
| Nothing selected (a non-empty list) | Detail panel: `Empty` "Select a note to see its sources and related notes." |
| Detail loading | The header, headline and tags render at once from the row's `EntrySummary`; Sources and Related appear when `entry_detail` resolves (no skeleton; empty sections stay hidden). |
| The selected note was removed elsewhere | Selection moves to the next row; nothing else. |
| Just captured | The note appears at the top of Today with its original text; when the rewrite arrives (`RefinementReady` or `EntryUpdated`; `RefinementStreaming` is ignored) the text is replaced in place (120 ms cross-fade, no badge; one line either way in the list; height animation in the detail panel as above). |
| Refining / researching | Status bar "Researching 1 note"; in the detail panel only "Finding more" next to Sources. |
| Refinement rejected (automatic) | Nothing visible; the original simply stays the text. |
| Sources unavailable | Under Sources, one muted line: "Sources are paused while offline." / "Private notes aren't searched online." / "Couldn't reach the sources. Trying again later." |
| Editing failed | As in "Editing a note". |

**Keys** (context `BookList`, list focused; §9): `Up`/`Down` move (detail follows), `Enter` open as full page, `Esc` clear the filter (does nothing when there is none; it never switches tabs), `E` edit, `I` insert in essay, `Shift+I` insert as…, `D` discuss, `A` archive, `T` tags, `C` add to folio, `P` private, `M` mark as reviewed, `R` find sources again, `Del` move to trash, `Ctrl+Z` undo the last of these, `/` or `Ctrl+E` focus the filter.

**API.** `query_entries(EntryQuery)` (views, filter, sort, paging), `entry_detail(id)` (detail panel; refresh on `CoreEvent::EntryUpdated`), `entry_versions` (G1, current text), `mark_seen(id)` (debounced on selection; it records reading, not review), `edit_text` (G23), `patch_entry` (kind, archive, private, tags, reviewed, user_source), `refine(id, style)`, `delete_entry`, `resolve_duplicate`, `set_resource_state`, `enrich(id, sources, force)` (Find more sources), `collections`/`create_collection`/`rename_collection`/`remove_collection`/`add_to_collection`/`remove_from_collection`, `complete_tags` (G22), `format_insert` + `record_insertion` (Insert in essay, through `WorkspaceRequest::InsertAtCursor` to the target essay), `start_dialogue` (Discuss), `prewarm`. Inbox dot: G6 (covered). Relative dates and groups: G9. Status-bar activity: G14. Trash date and canonical archive: G21. Mark all as reviewed: G26.

### 4.3 Version history — `Studio-History.dc.html`

Specified as a flow in §6. Screen summary: modal `Dialog` 720 px wide, centred, over the scrim; header 52 ("Version history", close `X`); body split into a 232 px version list (`#141519`) and the selected version's text; footer 60.

### 4.4 Capture — `Studio-Capture.dc.html`

**Layout.** `Dialog` 688 px wide, 164 px from the top of the window, over the scrim, surface `#17181C`, radius 12, dialog shadow; opened by `Ctrl+J` anywhere (and the sidebar row). The page behind stays visible under the scrim. Opening it sends `prewarm(Primary)`.
- Text field: `Textarea` over `TextareaState::auto_grow(2, 10)`, serif 19/29 `#ECECEF`, no border, padding 20 24 8; placeholder "A thought, a quote or a question" (derived). `Enter` is a newline.
- Chip row (padding 0 24 16): **Kind** chip ("Thought", `#1F2025`, radius 6, 12.5 px; tooltip "Kind, detected automatically · Ctrl+Shift+K"; clicking it opens a menu of every kind) and **context** chip ("from *On Idleness*" with `X`; Alt+C removes it) when an essay was open, or "from *On boredom*" when opened from a dialogue. A third chip appears only when the capture grammar found an author ("— Seneca"), and a "Private" chip (`Lock`) only when the note is private (Alt+P). Nothing else (R2).
- Footer 48 (top rule `#222329`): hints "Enter New line · Ctrl Shift K Change kind · Esc Close" (`Kbd` + 12 px `#8C8C96`), primary "Keep" with key-cap "Ctrl Enter".
- Components: `Dialog` (`.w(px(688.)).margin_top(px(164.)).close_button(false).entrance(DialogEntrance::FadeSlide)`), `Textarea`, chip `Button`s, `Kbd`, primary `Button`. The capture view entity is created once at start-up and reused, so opening takes one frame.

**Keeping.** `Ctrl+Enter` mints the `Capture::id`, disables the field, calls `capture`. On success the dialog is replaced by the **Kept pill** (40 px, popover surface and shadow, "✓ Kept · Thought") at the same top position for 400 ms, the scrim lifts, focus returns to where it was (saved `FocusHandle`), and `LiveRegion` announces "Kept". The refinement happens later, out of sight. On failure the text stays and a line appears under it in `#E5534B`: "Not kept yet: {reason}. Press Ctrl+Enter to try again." (retry reuses the id).

**Keys.** `Ctrl+Enter` keep; `Alt+Enter` keep and open the note; `Enter` newline; `Esc` close (the draft is kept); `Ctrl+Shift+K` cycle kind (Thought → Quote → Question → Excerpt → Observation → Insight → Reference → Automatic); `Alt+C` remove context; `Alt+P` private.

**API.** `capture(Capture)`, `save_draft` (300 ms after each change) / `load_draft`, `cb_text::capture::parse_capture` (kind detection, author grammar; UI-side), `prewarm`. Context chip: `Capture.context = Some(CaptureContext { doc, paragraph, doc_title })`; from a dialogue: `origin: EntryOrigin::Dialogue { dialogue, turns }`, `kind_hint: Insight`.

### 4.5 Command palette — `Studio-Command.dc.html`

**Layout.** `Dialog` 640 px, 108 px from the top, scrim. Input row 56 px: `Search` icon, query 16 px, `Esc` key-cap at the right. Results grouped: **Notes**, **Essays**, **Dialogues**, **Sources**, **Commands** (group header 12 px 500 `#8C8C96`; a group appears only when it has results; at most 3 rows per group while typing, 5 for Commands). Row 38 px: icon, title with the query highlighted (`#C9C8FF` 500), optionally one secondary text (an essay's matching section "II. Unscheduled attention", a source's "Graver · 2007 · Book", a quote's "— Seneca"); commands show their shortcut as a `Kbd` at the right. Highlighted row `#1F1F35`. Footer 40: "↑↓ Move · Enter Open · Ctrl Enter Insert in On Idleness" (the insert hint only when the highlighted item can be inserted and an essay is open; it names the target essay, §4.2). `Ctrl+E` is shown as the key-cap of the "Filter Common Book by "…"" command row.

**Empty query.** Recent (last 5 opened essays, notes and dialogues) and Commands (Capture a thought, New essay, Start a dialogue, Settings).

**Commands** (always available by name): every action of §9 with its chord, plus palette-only ones: Print, Export…, Snapshots…, Reveal in Explorer, Recalibrate models, Reset layout, Show/Hide sidebar, Show/Hide inspector, Show recent messages, Mark all as reviewed, Find sources on "{query}", Start a dialogue on "{query}", Filter Common Book by "{query}" (`Ctrl+E`).

**Components.** `Dialog` hosting `component::command::Command` over `CommandState` (`.searchable(true).highlight_matches(true).filterable(false)` for async results; `.on_query(..)` debounced 80 ms; `.on_confirm(..)`; `.header(..)`/`.footer(..)`; groups via `CommandGroup::new().label(..).items(..)`; items via `CommandItem::new().label(..).icon(..).action(..)`). `Command` binds Enter, Esc, Up, Down itself (command/state.rs:70–73). The hosting key context `Palette` binds `Ctrl+Enter` (insert the highlighted item into the target essay, reading `CommandState::selected_index`) and `Ctrl+E` (close the palette and open Common Book filtered by the query). Both must be bound in `Palette`: the dialog layer is outside the workspace element, so Workspace bindings do not fire there (§9.3). Opened with `Ctrl+P` (everything) or `Ctrl+Shift+P` (scoped to Commands); decided by the user on 2026-12-16 (§12 question 1).

**States.** Searching: results of the previous query stay until new ones arrive (no spinner unless > 150 ms, then a 12 px spinner in the input row). No results: "Nothing matches "stoic"." plus the three "… on "stoic"" commands. Search error: results from local commands only, no error text.

**API.** `search_everything(q, 20)` (notes, essays, dialogue turns), sources and essay sections: G10. Commands are local.

### 4.6 Insert from Common Book — `Studio-Insert.dc.html`

**Layout.** `CaretPopover` 664 px wide, anchored 8 px below the caret line (flips above when there is no room), popover surface and shadow, rendered in the deferred layer. It is clamped to the window and may overlap the inspector; **the inspector, the page and the caret never move** while it is open or when it closes. (Studio-Insert shows the inspector hidden because the user had hidden it.)
- Header 48: `Search` icon + input "Search Common Book…".
- Body: section label "Related to *Unscheduled attention*" (the caret's section; "Related to *this passage*" without headings), then options (36 px, single line, kind icon + text; quotes serif italic + "— Seneca"). The **highlighted** option (`#1F1F35`) expands in place to a preview: quote text serif italic 17/28 with a 2 px `#44436E` rule, attribution "— Seneca, *Moral Letters* 82", and one line `Check` + "Inserts word for word · Sourced on Wikiquote" (12 px `#8C8C96`). Other options stay one line.
- Footer 48: "Insert as" + `SegmentedRadio` **Quote · Citation · Link** for quotes and excerpts, **Text · Citation · Link** for the user's own notes (Text = their current text as a paragraph, `OwnWords { force_original: false }`); hints "Enter Insert · Esc Close". The selected segment starts at the kind's default (Quote, or Text).
- Typing filters the whole book. With an empty field the list renders when the related suggestions resolve or after 300 ms, whichever comes first, with related notes first and recent ones after; related results that arrive later are not inserted above the visible rows (no shift) and are used when the user types or reopens.

**Components.** `CaretPopover`, `Input` (the field keeps focus; `capture_action::<input::MoveUp>` / `MoveDown` on the popover root move the highlight and stop propagation; `InputEvent::PressEnter { secondary, .. }` inserts), `List` over `ListState<InsertPickerDelegate>` (`searchable(false)`), `SegmentedRadio` for Insert as.

**Keys.** `Enter` insert in the format selected in Insert as; `Ctrl+Enter` citation; `Alt+1` quote (block), `Alt+2` inline quote, `Alt+3` citation, `Alt+4` link, `Alt+5` footnote (P1), `Alt+6` own words; `Up`/`Down` move; `Esc` close and return to the caret. Formats not shown as segments (inline quote, footnote) are keyboard-only and listed in the Insert as control's tooltip. There is no "own words from the original" format: the original reaches an essay only after the user has seen it (Version history → Restore, or Copy text; R4).

**States.** No notes yet: "Nothing in your Common Book yet. Press Ctrl+J to capture something." No match: "No notes match "…"." Misattributed quote: the preview line reads "Often misattributed — check sources" in `#D9A441`; inserting is still allowed. Read-only document: the command is disabled with the reason "This file is read-only" and the popover does not open.

**API.** `suggest_for_passage(doc, passage)` (related), `query_entries` with text (search), `entry_detail` for the preview attribution (G11, covered), `format_insert(InsertTarget::Entry(id), format, cite_style)`, then the editor inserts the payload as one undo step and calls `record_insertion`.

### 4.7 Dialogue — `Studio-Dialogue.dc.html`

**Layout.** Sidebar (Dialogues active, recent dialogues as sub-rows) | content panel: page header, transcript, composer, context panel 320 | status bar.

**Page header.** Breadcrumb "Dialogues › On boredom". Then the mode button "Socratic ▾" (bordered, 28 px; menu of modes, each with a one-line description; choosing one = `dialogue_control(SwitchMode)`; opening it sends `prewarm(Primary)`). At the right, before More actions: the **phase strip** "✓ Terms — ● Counterexamples — Consequences — Recap" (12.5 px; done phases `#9A9AA4` with a check, the current phase `#ECECEF` 500 with a 6 px `#7B79FF` dot, later phases `#8C8C96`, dashes `#3A3B45`; hidden for modes without phases; accessible as one element named "Phase 2 of 4, Counterexamples"). More actions (`Ellipsis`): Keep insights… (`Ctrl+Shift+H`), Rename…, Challenge ▸ Gentle/Firm/Relentless, Reply length ▸ Shorter/Normal/Longer, Steer the next reply…, Think more deeply (check, `Ctrl+T`), Use the deep model (check; only when it is installed), Next phase (`Alt+N`), Export…, Archive.

**How a dialogue starts.** Discuss (from a note, a selection, the inspector or the palette) starts at once in the recommended mode (G13) and opens the dialogue as a tab; the mode can be changed with "Socratic ▾" at any time. New dialogue (the + menu, or Dialogues with none open) opens the mode picker first (States). Challenge, Think more deeply, the deep model and Use my book live in ⋯ and the context panel, not in a picker.

**Transcript.** Max width 680, centred.
- Seed: a collapsed button at the top with the seed question ("Is boredom a precondition for original thought?", 13 px, kind icon); expands (`Collapsible`) to show the seed note and "Open note".
- User turns: right-aligned bubble `#1A1B20`, radius 12, 14/22 Inter `#ECECEF`, max 80% width. Hover or focus reveals actions under the bubble: Keep this (`BookmarkPlus`, label shown), Copy (`Copy`). The last user turn also shows Edit (`Pencil`; edit and resend).
- Assistant turns: no bubble, serif 17/29 `#C4C4CC`; the question the turn ends with in weight 600 `#ECECEF`. Hover or focus reveals Keep this, Copy, and Try again (last turn only). There is no "Insert into essay" on turns: model text reaches an essay only after the user keeps it as a note and inserts that note.
- Thinking (when Think more deeply was on): a collapsed row above the reply, 12.5 px `#8C8C96`, `ChevronRight` + "Thought for 12 s"; expanding shows the reasoning in serif 15/24 `#9A9AA4`. It is never re-sent.
- Speaker names are not shown; they exist for screen readers ("You:", "qwen3.5:9b:").
- A 24 px fade at the top of the transcript (`TopFade`); new turns follow the tail unless the user scrolled up (then a "Jump to latest" button appears).
- Turns are focusable (`F6` reaches the transcript; `Up`/`Down` move between turns); a focused turn takes the `Message` keys of §9.
- Text size: `Ctrl+=` / `Ctrl+-` / `Ctrl+0` change the transcript's text size (90–150%, stored per window), like page zoom in essays.
- Components: `MessageScroller` over `MessageScrollerState`, `Message` (user bubble alignment end), `TextView` over `TextViewState::markdown` with `push_str` for deltas and `TextViewMotion::with_stream_fade(300 ms)`, `Marker` for status rows, `Collapsible` seed and thinking block.

**Composer** (bottom, max width 680; `#17181C`, 1 px `#26272D`, radius 10): `Textarea` (14/22, placeholder "Write your answer…", auto-grow 1–8 lines, `submit_on_enter(true)`), and **inside the same frame**, under the text, the move chips for the mode (`Hint`, `Ask differently`, `Counterexample`, `Wrap up`; `#1D1E23`, 12.5 px; `Alt+1..4`) with Send (`Enter`) at the right, which becomes **Stop** (`Square` icon, `Esc`) while a reply streams. "Steer the next reply…" adds a one-line `Input` above the composer ("Guide the next reply…", `X` to remove) that is sent with the next turn only.

**Context panel (320).** Header "Use my book" + `Switch` + Hide panel. On: "The model reads these notes as background." and the notes in use (kind icon + one line each, up to 5; G8). Off: "Turn on to let the model read related notes from your Common Book." For modes with a state card (`ModeStateView.card`: Toulmin map, Devil's advocate scorecard, Dialectic thesis), the panel's lower half shows it under a rule: a 12 px 500 `#9A9AA4` label ("Argument map", "Scorecard") and one row per item (12 px `#8C8C96` label, 13 px `#DCDCE1` value). Hidden for modes without a card.

**Attention, prewarm and waiting.** The composer calls `set_attention(Composing { dialogue })` while it has focus and text, `AwaitingReply { dialogue }` from send until `TurnFinished`, and `Idle` after 60 s without input. `prewarm(Primary)` as in §4.1. Waiting reasons (`DialogueEvent::Waiting`, structured by G24) appear as one `Marker` row after 150 ms:

| Reason | Marker copy |
|---|---|
| The model is loading | "Loading qwen3.5:9b…" |
| Reading a long history before the first word (prefill estimate from DESIGN §6.3, shown only when above 3 s) | "Thinking… about 6 seconds" |
| Queued behind another reply or a harvest | "Waiting for the previous request…" |
| The deep model is loading | "Loading the deep model. This takes about 30 seconds." |
| Another app holds the model and the user declined, or `allow_evict_foreign` is false | No marker: an inline `Alert` "Another app is using qwen3.5:9b, so this wasn't sent." + Retry (the draft goes back into the composer). |

On `DialogueEvent::Restarted` (the turn was preempted and restarted), the partial text fades out over 120 ms and the marker returns; the new deltas then stream as usual.

**States.**
| State | Shown |
|---|---|
| New dialogue | Mode picker in the transcript area: list of modes with descriptions (`List`, recommended mode highlighted); Enter starts. |
| Loading the dialogue | After 150 ms, three skeleton turns. |
| Failed to load | Inline `Alert`: "Couldn't open this dialogue. {reason}" + Retry. |
| Waiting for the model | Marker rows above; the composer stays editable. |
| Streaming | The reply grows; its last words fade in (`#A6A6B0` → `#8C8C96` → final); a 2 px caret after the last word; `aria-busy`; Stop replaces Send. |
| Stopped | The partial reply stays, followed by a quiet "Stopped" `Marker` and Continue (`Alt+.`). |
| Error | Inline `Alert` under the partial reply: "The reply stopped: {reason}." Try again / Keep what's there. |
| Model not running | Composer disabled-focusable with "Local AI isn't running." + "Start" (= `retry_ollama`) + "Model settings". |
| Deep model closed by the memory watchdog | A `Marker` row: "Deep thinking was closed to keep the PC responsive." The next turn uses qwen3.5:9b. |
| Busy | Sending while a reply streams is not possible (Enter does nothing; the draft is kept and can be sent afterwards). |

**Keeping insights.** "Keep this" on a **user** turn opens Capture prefilled with the turn's text (kind Insight, context chip "from *On boredom*", origin `Dialogue { dialogue, turns }`); the user keeps it as their own words. "Keep this" on an **assistant** turn saves it directly with `save_insights` as a model-authored insight (`author: Model`, linked to the dialogue), and the Kept pill ("✓ Kept · Insight") confirms. Keep insights… opens the dialog of §4.10.

**API.** `start_dialogue`, `dialogue(id)`, `list_dialogues` (sidebar, "All dialogues…"), `send_turn` (with `TurnOptions` for steer, length and think), `stop_turn`, `regenerate`, `edit_and_resend`, `continue_reply`, `dialogue_control` (mode, challenge, next phase, rename, archive, use book), `harvest` + `save_insights` (Keep insights, Keep this on assistant turns), `export_dialogue` (G19), `set_attention`, `prewarm`, events `CoreEvent::Dialogue(DialogueEvent::{Waiting, TurnStarted, Restarted, Delta, TurnFinished, StateChanged, Context})`. Notes in use: G8. Mode names, descriptions and the recommended mode: G13. Waiting reasons: G24.

### 4.8 Settings — `Studio-Settings.dc.html`

**Layout.** Opens as the "Settings" tab (a singleton; gear pressed). Page header: breadcrumb "Settings › Models", search "Search settings…" (260 px). Section nav 216 px: General, Writing, Common Book, Sources, Models, Privacy, About (13 px rows; current `#1D1D31`, `#F2F2F4` 500, as in the mockup). Content max 680, padding 28 48: page title (22/28 600) + one-sentence description (13 px `#9A9AA4`), then cards (`#16171B`, 1 px `#222329`, radius 10) whose rows collapse.

**Models page (the mockup).**
- "Models — Common Book runs its language models on this PC with Ollama."
- Card "● Ollama is running — Started by Common Book. It stops when you quit." (collapsed; expands to the address, version, and "Use a different Ollama…"). External: "Using the Ollama app already running on this PC." Not installed: "Ollama isn't installed." + "Get Ollama" (opens the download page) + "Check again".
- Card **Primary model** "qwen3.5:9b — Dialogues, refining your notes and finding sources" (expanded): Status "Ready"; Speed "Fast enough for conversation" (tooltip "About 33 tokens per second"; "Slow for conversation" below the calibration floor; "Not measured yet" + "Measure now" when no calibration exists); On the GPU "84% of the model" (as in the mockup; "GPU" is the label Windows Task Manager uses); buttons "Change model…" and "Recalibrate"; footnote "Last measured today".
- Card **Fast model** "qwen3.5:4b — Quick background work, like tagging new notes" (collapsed).
- Group **Optional**: Embedding model "qwen3-embedding:0.6b — Finds related notes while you write" with a `Switch`; Deep model "qwen3.6:35b-a3b — Sharper thinking in Dialogues. Needs 12 GB of free memory." with Download (23 GB) → `Progress` + "2.1 of 23 GB · About 9 minutes left" + pause.
- **Advanced** (collapsed): "Conversation memory: Standard / Long" (the Primary's context size), "Let background work use the graphics card when it's idle", "Run one model at a time (steadier on busy PCs)", and "When another app's model is in the way: Ask each time / Always unload it / Never unload it".
- Warnings that wait for the user (§8.1) appear as a quiet `Alert` at the top of the card they concern: spill ("qwen3.5:9b is running partly in memory because another app is using the graphics card. Replies are slower." + Recalibrate + "Use qwen3.5:4b for dialogue"), Ollama too old ("Common Book needs a newer Ollama (0.30 or later)." + Get Ollama), port conflict ("Port 11434 is used by another program." + Open settings), single-lane fallback ("Background work now waits while you talk, because Ollama can't keep three models loaded."), a failed helper download (+ Retry).

**Change model… (the model advisor).** A `Dialog` 560 px: "Choose the model for dialogues". The installed models that fit this PC, one row each (name, one plain line such as "Fast enough for conversation" or "Not measured on this PC", "Benchmark" secondary button, "Use" primary button on the selected row). A collapsed "Not recommended on this PC" group lists the others with their reason ("Too slow here", "Too large for this PC") and Benchmark only. Benchmark measures that model (`benchmark_model`, G27; it asks through the gate if another app holds the graphics card) and replaces the row's line with the result.

**Other pages (no mockup; same card pattern).** General: Theme (Studio Dark; more later), Interface size (100%, 112.5%, 125%, 150%), Reduce motion (Follow Windows / On / Off), Open at start (last session / nothing). Writing: Essays folder, Prose font (Source Serif 4, Georgia, Cambria, Segoe UI), Default zoom, Autosave, Spelling language, Smart punctuation, Citation style. Common Book: Refine new notes (Automatically / Ask / Never), Refinement style, Capture shortcut (system-wide, P1), New notes are private. Sources: one switch per source; "Look up new notes on Wikipedia right away" and "Search OpenAlex with the text of short notes" (both off by default; copy as in §4.9); OpenAlex key (Set / Replace / Clear; never shown); Download Gutenberg catalogue. Privacy: Work offline, What leaves this PC (plain explanation), Sent to the internet (log, opens a sheet), "Recent model requests (for troubleshooting): Keep / Clear" (G28), "Logs: Show / Clear" (G28). About: version, Show logs, Show data folder, **Recent messages** (the last 20 notices of this session, newest first: time, title, and the notice's action; also opened by the palette command "Show recent messages"), Licences.

**Behaviour.** Every change is saved immediately: `update_settings(SettingsEdit { ops: [SettingsOp::Set { pointer, value }] })` for exactly the field changed; the status bar says "✓ Changes are saved as you make them". Search filters rows across pages by title, description and keywords.

**States.** Search finds nothing: "No settings match "…"." Settings file from a newer version (opened read-only, DESIGN §11): every control disabled-focusable with the reason "Settings are read-only because they were saved by a newer version of Common Book", plus the Notification of §8.1.

**Components.** `component::setting::Settings` (settings.rs:39; `.sidebar_width(px(216.))`, `.searchable(true)`, `.page(SettingPage)`), `SettingPage::new(title).description(..).group(..)`, `SettingGroup::new().title(..).item(..)`, `SettingItem::new(..)` with `SettingField::{switch, dropdown, input, number_input}` for plain rows and `SettingItem::render(..)` for `ModelCard`s. If the `Settings` shell cannot be restyled to the Studio look (its own sidebar and group frames), Build the page frame (nav `List` + `Scrollable` content) and keep `SettingField` rows. **Unverified visually.**

**API.** `settings`, `update_settings`, `system_status` + `CoreEvent::System` (Ollama card, footer dot), `model_inventory` (installed, size, loaded share), `machine_facts` (speed, measured date), `calibrate` (Recalibrate, Measure now, Benchmark), `pull_model` (downloads), `secrets_status`/`update_secrets`, `retry_ollama`. Per-role status: G3; download size and memory need of models not installed: G4; benchmarking one model: G27; clearing model requests and logs: G28.

### 4.9 Welcome (first run) — `Studio-Welcome.dc.html`

**Layout.** No sidebar, tabs or status bar. Title strip with the brand tile, "Common Book" and caption buttons. Centred card 880 x 440 (`#17181C`, radius 12, dialog shadow): steps rail 256 px on the left, step content on the right, footer.
- Rail: "Welcome to Common Book" (15/22 600); steps **1 Essays folder** (done: check + "Documents\Essays"), **2 Local AI** (current: indigo number), **3 Sources and privacy**; bottom note "You can change any of this later in Settings."
- Step 1: folder path with "Change…" (`App::prompt_for_paths`); default `Documents\Essays`.
- Step 2 "Set up local AI": "Common Book's AI runs entirely on this PC, through Ollama. Nothing you write is sent to an online AI service." Box (`#1B1C21`): "● Ollama is running"; model row (`Sparkles` 16 px `#A5A3FF`) "qwen3.5:9b — For writing and dialogue" with a pause button, `Progress` 42%, "2.8 of 6.6 GB", "About 4 minutes left". The two helper models download after it without separate rows. While qwen3.5:9b is not installed and qwen3.5:4b is, one line under the row: "Until it finishes, dialogues use qwen3.5:4b."
- Step 3 "Sources and privacy": one switch per source with one plain line each; "Work offline" switch; and the two opt-in exceptions, **off by default**, with this exact copy:
  - "Look up new notes on Wikipedia right away" — "Sends the first words of each new note to Wikipedia before the model has analyzed it." (`network.instant_wikipedia`)
  - "Search OpenAlex with the text of short notes" — "Sends the full text of notes of 40 words or fewer to OpenAlex to find related papers. Otherwise only search terms written by the model are sent." (`network.semantic_query_policy`: on = `OriginalIfShort`, off = `GeneratedOnly`)
  - "What leaves this PC" (a disclosure with the plain explanation of DESIGN §11), and the note "An OpenAlex key can be added later in Settings > Sources."
- Footer: "You can start writing while it downloads." + Back / Continue → (primary). The last step's primary is "Start writing": it stores `consent_version` (the version of this step's copy) and `first_run_done`, and opens a new Untitled essay (§2.5).

**States.**
| State | Shown |
|---|---|
| Ollama not installed | "Ollama isn't installed. Common Book needs it for its local AI." + "Get Ollama" + "Check again"; Continue stays enabled (writing works without AI). |
| Ollama not running | "Ollama isn't running." + "Start Ollama" (= `retry_ollama`). |
| Ollama too old | "Common Book needs a newer Ollama (0.30 or later)." + "Get Ollama" + "Check again"; downloads disabled with that reason. |
| Not enough disk space | "Not enough free space: qwen3.5:9b needs 8.6 GB, 5.1 GB free." + "Check again" (the model size + 2 GB, DESIGN §7.3). |
| Downloading | The row above. |
| Paused | "Paused · 2.8 of 6.6 GB" + Resume (pause = drop the stream; resume = call `pull_model` again; Ollama resumes partial pulls). |
| Download failed | Inline error under the row: "The download stopped: {reason}." + Retry. |
| Offline | Downloads disabled with "Downloads are off while you work offline." |
| Helper downloads fail after Welcome closed | A Warning notice (§8.1): Settings > Models card Alert with Retry, footer "· needs attention". |

**Calibration.** After the Primary model's download finishes, core runs an **automatic calibration** (`calibrate_automatic`, G25) that never asks a question: if measuring would unload another app's model, it does not run, and Settings > Models shows "Not measured yet" + "Measure now" (an explicit `calibrate`, which asks through the gate). "Quiet" means no dialog and no progress UI; the footer shows "· loading" while it runs. Calibration never opens a question during Welcome.

**Components.** `Stepper::new(..).vertical().selected_index(ix).items(..)` (or Build `StepsRail`), `Progress`, `Button`, `Switch`, `Collapsible`, `Root`-level centred `div` (not a `Dialog`: there is nothing behind it).

**API.** `settings`/`update_settings` (library_dir, network, consent_version, first_run_done), `system_status`, `model_inventory`, `model_offers` (sizes before download, G4), `pull_model`, `retry_ollama`, `calibrate_automatic` (G25). Step list and resume-after-restart: G5.

### 4.10 Keep insights (no mockup)

Opened with ⋯ → Keep insights… or `Ctrl+Shift+H` in a dialogue. `Dialog` 640 px, 108 px from the top, scrim, surface `#17181C`.
- Header 52: "Keep insights from *On boredom*" (14/20 600) and close `X`.
- Body (max height 480, scrolls): one candidate per row (`HarvestResult.insights`, 3 to 8). Row: `Checkbox` (checked by default) + the statement on one line, serif 15/24 `#DCDCE1`, truncated. The **focused** row expands in place to an editable `Textarea` (serif 15/24, auto-grow up to 6 lines) and shows one muted line under it, 12 px `#8C8C96`: "Your words" (an exact excerpt of a user turn) or "Summarised by qwen3.5:9b". No badges, no per-row icons; authorship is also part of each row's accessible name ("Your words: …"). Editing a model summary makes it yours: the line changes to "Your words, edited" and it is saved as user-authored.
- Under the rows, a collapsed `Collapsible` "More from this dialogue" with the thesis suggestion, the open questions and the strongest unanswered objection, each with its own checkbox (unchecked by default).
- Footer 52 (top rule `#222329`): hint "Space Select · Esc Close" (`Kbd`), primary "Keep selected" with key-cap "Ctrl Enter" (disabled-focusable with "Select something to keep" when nothing is checked).
- Keeping calls `save_insights(id, picks)`; the dialog closes and the Kept pill shows "✓ Kept · Insights". The new notes appear in Common Book's Inbox; nothing is added to the seed note's display.

**States.** Loading (`harvest` running): after 150 ms, three skeleton rows and the line "Reading the dialogue…" (12 px `#8C8C96`). Nothing to keep (fewer than one candidate): `Empty` "Nothing to keep yet. Keep talking." Error: inline `Alert` "Couldn't read the dialogue: {reason}." + Try again. Saving failed: the dialog stays open with a footer line in `#E5534B` "Couldn't keep these: {reason}."

**Keys** (context `KeepInsights`): `Up`/`Down` move between rows, `Space` toggle the focused row, typing edits the focused row, `Ctrl+Enter` keep selected, `Esc` close.

**Components.** `Dialog`, `Checkbox`, `Textarea`, `Collapsible`, `Skeleton`, `Empty`, `Alert`, `KeptPill`. This is DESIGN §4.18's `HarvestDialog`.

### 4.11 Screens and surfaces without a mockup

| Surface | Spec |
|---|---|
| All essays / All dialogues | The command palette scoped to that kind (no separate list screen in v1). |
| Questions from the core (`CoreEvent::Question`) | `open_alert_dialog` with the question's choices; "Remember my answer" `Checkbox` when `offer_remember`. |
| Database won't open | Small window before the workspace (DESIGN §9.6): reason, backups newest first, Restore from backup / Show data folder / Quit. |
| Recovered text (after a crash) | **One** `Dialog` (560 px) at start-up for all documents with recovered text (`recovery_items`): "Common Book kept unsaved text" and one row per document (title 13 px `#ECECEF`, "from 10:42 today" 12 px `#8C8C96`, and Restore / Discard as a per-row `SegmentedRadio`, Restore selected). Footer: "Discard all" (secondary) and "Apply" (primary); "Restore all" is the default state. Restoring opens the document with the recovered text as one undo step after its saved text (`resolve_recovery`). No comparison view. |
| Snapshots | `Sheet` from the right (`open_sheet_at(Placement::Right, ..)`): list of snapshots (time only: "Today 10:42", "Yesterday 18:05"); selecting one shows its text read-only, with a header line "1,240 words · Today 10:42"; Restore replaces the document as one undo step. No diff (R4). |
| Critique (P1) | A fourth inspector segment, **Comments**, appears only while a critique of the current essay is open: one row per comment (the quoted words in serif italic 13 px, the comment in 13 px `#DCDCE1`); the commented words get a 1 px `#7B79FF` underline in the page; Discuss on a comment starts an Essay critic dialogue; "Close critique" removes the segment and the underlines. |
| Inbox review (P1) | Full page, one note at a time; keys from DESIGN §1 F3 **without** `O` (the original is reached through Version history, `V`, never kept sight unseen); it never shows the original next to the current text. |

---

## 5. Formatting toolbar (essays)

### 5.1 Controls, in order

42 px bar under the page header; buttons 30 x 30 (explicit `.w(px(30.)).h(px(30.))` on every control, because `Toolbar::child` imposes its own size), radius 6, icon 16 px `#A6A6B0`; hover: `Button`s `#1A1B20` (`ButtonVariant::Custom`), `Toggle`s the theme accent `#1F1F35` (fixed by the kit); separators 1 x 18 px `#26272D`, margin 0 6. The bar is `cb_ui_editor::toolbar::EssayToolbar` (richtext-editor.md §10, D11): a `component::toolbar::Toolbar::new("format")` with one `ToolbarGroup` per group (the Group column is its accessible name); separators go in with `Toolbar::content(Separator::vertical())`. Each control renders the view's `active_state()` and dispatches the editor's actions, so its tooltip shows the real chord. Chords in this table are the ones richtext-editor.md §11 defines.

| # | Group | Control | Icon / label | Tooltip and shortcut | Type | Active state |
|---|---|---|---|---|---|---|
| 1 | History | Undo | `Undo2` | Undo (Ctrl Z) | `Button` | disabled when nothing to undo |
| 2 | | Redo | `Redo2` | Redo (Ctrl Y) | `Button` | disabled when nothing to redo |
| — | separator | | | | | |
| 3 | Style | Paragraph style | "Normal text" + `ChevronDown`, 124 x 30, 13 px `#D4D4DA` | Paragraph style | `Button` + `DropdownMenu` | label shows the caret paragraph's style; "Mixed" over a multi-style selection |
| — | separator | | | | | |
| 4 | Text | Bold | `Bold` | Bold (Ctrl B) | `Toggle` | pressed `#25253F` / icon `#C9C8FF`; on when the selection or caret is bold |
| 5 | | Italic | `Italic` | Italic (Ctrl I) | `Toggle` | same |
| 6 | | Underline | `Underline` | Underline (Ctrl U) | `Toggle` | same |
| 7 | | Strikethrough | `Strikethrough` | Strikethrough (Alt Shift 5) | `Toggle` | same |
| — | separator | | | | | |
| 8 | Link | Link | `Link` | Link (Ctrl K) | `Toggle` | pressed when the caret is inside a link; click opens the link popover (§4.1) |
| — | separator | | | | | |
| 9 | Lists | Bulleted list | `List` | Bulleted list (Ctrl Shift 8) | `Toggle` | pressed inside a bulleted list |
| 10 | | Numbered list | `ListOrdered` | Numbered list (Ctrl Shift 7) | `Toggle` | same |
| 11 | | Checklist | `ListChecks` | Checklist (Ctrl Shift 9) | `Toggle` | same |
| — | separator | | | | | |
| 12 | Quote | Block quote | `Quote` (as in Studio-Write) | Quote (Ctrl Shift .) | `Toggle` | pressed inside a Quote paragraph |
| — | separator | | | | | |
| 13 | Insert | Insert | `Plus` + "Insert" + `ChevronDown` (13 px `#B4B4BD`) | Divider, table, image, quote from Common Book | `Button` + `DropdownMenu` | — |
| right | View | Zoom | "100%" + `ChevronDown` (12.5 px tabular) | Zoom | `Button` + `DropdownMenu` | label = current zoom |
| right | | Find | `Search` | Find (Ctrl F) | `Button` | pressed while the find bar (§4.1) is open |

Insert menu: Quote from Common Book… (`Ctrl+;`), Divider, Table (2 x 2; P1), Image… (P1), Footnote (P1). P1 items are not shown in P0 builds. Zoom menu (checked current): 80%, 90%, 100%, 110%, 125%, 150%, 175%, 200%; Zoom in (`Ctrl+=`), Zoom out (`Ctrl+-`), Reset (`Ctrl+0`). Zoom scales the page (all paragraph styles together) and is stored per window, not in the file.

**Keyboard.** Focus stays in the editor: toolbar buttons are not tab stops while the page is focused (`Tab` indents list items). `Alt+F10` (as in Word; P1) and `F6` move focus to the first enabled control; Left/Right move between controls (wrapping; `base::Toolbar` roving focus); `Esc` returns focus to the caret. Every toolbar action is also an editor action with its shortcut shown, so the toolbar is never required.

**Disabled state.** While the document is read-only or still loading, every control except Zoom and Find is disabled-focusable with the reason in its tooltip ("This file is read-only"; `Toolbar::disabled` only stops arrow navigation; each control is disabled by its owner).

### 5.2 Paragraph style menu

`PopupMenu` built with `menu_element_with_check(checked, action, |..| row)`, each row rendered **in its own style** at a reduced size so the menu previews the result:

| Style | Menu row preview | Shortcut |
|---|---|---|
| Normal text | serif 14.5 | Ctrl Alt 0 |
| Title | serif 20 600 | — |
| Heading 1 | serif 18 600 | Ctrl Alt 1 |
| Heading 2 | serif 16 600 | Ctrl Alt 2 |
| Heading 3 | serif 14.5 600 | Ctrl Alt 3 |
| Quote | serif 14.5 italic with a 2 px rule | Ctrl Shift . |
| Code | Cascadia Mono 13 | — |

The order and the Code style follow richtext-editor.md §10. The Markdown mapping is owned by richtext-editor.md (D4: a *TitleFirst* document saves Title as `#` and Heading 1–3 as `##`–`####`; a *Plain* document uses `#`–`###` for Heading 1–3). On keyboard layouts with AltGr the `Ctrl+Alt+digit` chords are dropped (richtext-editor.md risk 2) and the menu remains.

### 5.3 Paragraph styles on the page (at 100% zoom)

| Style | Font | Size / line height | Weight | Colour | Spacing |
|---|---|---|---|---|---|
| Title | Source Serif 4 | 36 / 44, tracking -0.015em | 600 | `#F4F4F6` | 6 below (then the meta line, then 30) |
| Heading 1 | Source Serif 4 | 24 / 32, -0.01em | 600 | `#F0F0F2` | 8 below |
| Heading 2 | Source Serif 4 | 20 / 28, -0.008em | 600 | `#F0F0F2` | 6 below |
| Heading 3 | Source Serif 4 | 17 / 30 | 600 | `#F0F0F2` | 4 below |
| Normal | Source Serif 4 | 17 / 30 | 400 | `#D4D4DA` | 30 below (8 before a list) |
| Quote | Source Serif 4 italic | 19 / 30 | 400 | `#DCDCE1` | 2 px rule `#3A3B45`, padding-left 22, 20 below; attribution 14.5 / 24 `#9A9AA4` |
| Lists | as Normal | | | markers `#8C8C96` | indent 26, 1 between items, 18 below |
| Bold runs | | | 600 | `#F4F4F6` | |
| Links | | | | `#A5A3FF`, underline on hover | |
| Inline code | Cascadia Mono 15 | | | `#DCDCE1` on `#1A1B20`, radius 4 | |

Heading 2 and 3 are derived (the mockup shows Title and Heading 1 only).

---

## 6. Version history flow

**Purpose.** The only place an original (as-captured) text, an older version or an unused AI rewrite is shown (R4).

**Entry points.** Common Book detail panel and full page: More actions (`⋯`) → **Version history…**; the command palette ("Version history" while a note is selected); `V` in Inbox review (P1). Never from a list row directly.

**Dialog** (`Studio-History.dc.html`). `Dialog` 720 px wide, centred, scrim, `.close_button(true)`.
- Header 52: "Version history" (14/20 600) and close `X`.
- Left list 232 px (`#141519`, rule `#222329` on the right, padding 10, gap 2): one row per version from `entry_versions` (G1), newest first. Row (padding 9 10, radius 7): icon 15 px `#8C8C96` + title (13 px `#D4D4DA`) + one meta line (12 px `#8C8C96`). Icons: `Sparkles` for AI rewrites and summaries, `PenLine` for the original and the user's edits.
  - The current version's title is "Current version", meta "AI rewrite · Today 10:42" (or "Your edit · …", "As captured · …", "Summary by qwen3.5:9b · …");
  - older rewrites: "AI rewrite", meta "Dec 12";
  - flagged rewrites that were never shown: "AI rewrite (not used)", meta "Dec 12";
  - the user's edits: "Your edit", meta "Dec 12";
  - the first original: "Original", meta "As captured · Today 10:42".
  The selected row is `#1F1F35`, title `#F2F2F4` 500, meta `#A6A6B0`, icon `#B9B8FF`. Opening the dialog selects **Original** when the current version is an AI rewrite (that is what the user came for), else the newest non-current version.
- **Quotes and excerpts** list only their original versions (the quotation and the user's corrections of it); a gloss is never a version (G1).
- Right pane (padding 28 32): the selected version's full text, serif 20/31 `#ECECEF` (quotes italic), and under it a context line 12.5 px `#8C8C96`: "Captured Today at 10:42 while writing *On Idleness*" (for the original; G2), "Rewritten by qwen3.5:9b · Today 10:42" (for a rewrite), "Edited by you · Dec 12" (for an edit). No diff, no highlighting of differences, no "faithfulness" score.
- Footer 60 (top rule): left "Restoring never deletes a version." (12.5 px `#8C8C96`); right "Copy text" (secondary, `Copy`) and **"Restore this version"** (primary, `RotateCcw`). When the selected version is the current one, Restore is replaced by a quiet "This is the current version".

**Restore.** Calls `restore_version(entry, version)` (G1). Core makes that text current by moving a pointer (the headline), keeps every version, appends nothing and re-runs no stage. The dialog closes; the detail headline cross-fades in place; `LiveRegion` announces "Restored the original" (or "Restored this version"). No toast. Restoring is reversible by opening Version history again and restoring another version.

**Copy text.** Copies the selected version's text; the button label changes to "Copied" for 1.5 s.

**Keys** (context `VersionHistory`). `Up`/`Down` select a version (list focused on open), `Ctrl+C` copy the selected text, `Ctrl+Enter` restore, `Esc` close.

**Components.** `Dialog` (`.w(px(720.)).centered()`), `List` over `ListState<VersionListDelegate>`, `Scrollable` text pane, `Button` secondary + primary, `component::clipboard::Clipboard` or `App::write_to_clipboard`, `LiveRegion`.

**API.** `entry_versions(id)` and `restore_version(id, VersionRef)` (G1), capture context (G2). Until G1 exists the dialog can be built from `entry_detail(id)` (`originals`, `refinements` filtered to `Rephrase(_)`, `UserEdit` and `Distilled` with status `Ok` or `Flagged`, and `headline`) and `set_headline`, but restoring an older original needs G1.

**States.** Loading (after 150 ms): two skeleton rows and three skeleton lines. A note with one version: the dialog still opens with one row and the footer note "This note has only one version." (Restore hidden). Restore failed: inline line in the footer in `#E5534B` "Couldn't restore: {reason}" and the dialog stays open.

---

## 7. Progressive disclosure rules

1. **Lists show one line.** Note rows: icon + text + relative date. Dialogue sub-rows: title only. Essay sub-rows: title only. Palette rows: title + at most one secondary text.
2. **Detail follows selection, not hover.** The detail panel shows the selected note. Hover and keyboard focus only reveal actions (Insert, Discuss, Copy, Keep this, Not relevant), never information.
3. **Actions appear where the pointer or focus is.** Per-row and per-message actions are hidden until hover or keyboard focus; they are always also in a menu and on a key.
4. **Collapsed by default:** dialogue seed, thinking blocks, Settings cards other than the one that needs attention, Advanced sections, the full page's secondary sections, "More from this dialogue", error Details, Folios in the sidebar.
5. **Explicit requests only.** Sources for a section, version history, Archived and Trash, Sent-to-the-internet logs, recent messages and model details appear only when asked for.
6. **No counts** (R3, with its list of allowed numbers) and **no diffs** (R4), anywhere.
7. **One line of provenance at most** by default, and only when it matters (a disputed attribution, a near-duplicate, a quote's gloss in the detail panel).
8. **Empty states teach one thing** with one action (§4 tables), never a tutorial. The empty workspace (§2.5) is the one exception, with three.
9. **Errors are inline where the work is**; a `Notification` only for a failed save and for errors that need a decision (§8.1).
10. **The status bar carries ongoing activity and out-of-sight confirmations**, so screens do not need per-item spinners or toasts.

---

## 8. States (global rules)

| Kind | Rule | Component |
|---|---|---|
| Empty | Centred in the area that is empty; title 13 px `#ECECEF`, one sentence `#9A9AA4`, at most one action. Empty sections inside a panel are hidden instead (no "None" text). | `Empty` |
| Loading | Nothing for 150 ms (`DelayedLoading`), then skeleton rows that match the final layout (list rows, prose lines). Spinners only for activity without a known layout (11–14 px, `#A5A3FF`). | `Skeleton`, `Spinner` |
| Background work (refining, researching) | Never shown per item. Status bar line on Common Book; "Finding more" in the selected note's Sources. | `Spinner` in `StatusBar` |
| Streaming | The text grows in place with a 300 ms word fade and a caret; the container is `aria-busy`. | `TextView` + `TextViewMotion` |
| Error | Inline, in the surface where the action happened, in plain words, with Retry when it can work (§8.3). | `Alert` (quiet) |
| Offline / model not running | One status-bar line in the system slot and disabled-focusable controls with the reason in their tooltip. | `StatusBar`, `Tooltip`, `A11yDisabledExt` |
| Success | No toast. The changed thing is the confirmation; Capture and Keep this show the 400 ms Kept pill; removals and out-of-sight changes get a status-bar line (§8.2). | `KeptPill`, `StatusSlots` |

### 8.1 Notice routing (`CoreEvent::Notice`)

Core emits `UserNotice { level, title, body, action }`. The shell routes each one; nothing is shown as a toast.

| Notice | Level | Where it appears |
|---|---|---|
| Anything with `NoticeLevel::Success` | Success | **Dropped** (R5). Logged at debug level. |
| Single-lane fallback after an eviction (R6), Common Book's Ollama started on a private port, single-model mode entered or left, a non-fatal panic ("Something went wrong in {area}. Your work is safe."), other Info | Info | The status bar's system slot for 8 s (title + action link), then kept in Settings > About > Recent messages (with "Show logs" for panics). |
| Spill (Recalibrate / Use qwen3.5:4b for dialogue), Ollama too old ("qwen3.5 needs a newer Ollama"), port conflict, a failed helper download (Retry), calibration that could not run | Warning with an action | A quiet inline `Alert` at the top of the Settings > Models card it concerns (§4.8); the sidebar footer shows the `#D9A441` dot and "· needs attention" until it is resolved or dismissed; also kept in Recent messages. |
| "Deep thinking was closed to keep the PC responsive." | Warning | A `Marker` row in the dialogue that used the deep model (§4.7); Recent messages. |
| `NoticeAction::Retry(JobId)` for work the user can see (sources of the selected note, a dialogue turn, an export) | Warning | Inline where that work is shown, with Retry (`core.retry(job)`); otherwise Recent messages with Retry. |
| Common Book closed unexpectedly last time ("Common Book closed unexpectedly at 10:42. Unsaved text was kept for recovery." + Show logs), settings saved by a newer version (opened read-only; + Show settings folder) | Error that needs a decision | One `Notification` with its action, which stays until dismissed; also kept in Recent messages. The crash notice is shown after the Recovered text dialog, not before. |
| Failed save | Error | Status bar left slot (§2.4) and one `Notification` with Retry. |

**Showing a `CoreError`.** `{reason}` in every message of this document is `CoreError.title`. `CoreError.detail`, when not empty, sits behind a "Details" disclosure in the inline `Alert` or `Notification` (12 px mono `#9A9AA4`, selectable). Retry appears only when `CoreError.retryable` is true.

### 8.2 Undo and confirmation lines

A verb that removes the item from the current view, or changes something the user cannot see, shows one line in the status bar's left slot for 6 s. Other verbs confirm themselves by the visible change.

| Verb | Line | Inverse call for Undo (`Ctrl+Z` in the list or detail panel, or the Undo link) |
|---|---|---|
| Archive (`A`) | "Archived · Undo" | `patch_entry { archived: Some(false) }` |
| Move to trash (`Del`) | "Moved to trash · Undo" | `delete_entry(id, DeleteMode::Restore)` |
| Mark as reviewed (`M`) | "Marked as reviewed · Undo" | `patch_entry { reviewed: Some(false) }` |
| Mark all as reviewed (Inbox) | "Inbox cleared · Undo" | `set_reviewed(ids, false)` with the ids `mark_inbox_reviewed` returned (G26) |
| Add to folio (`C`) | "Added to Stoicism · Undo" | `remove_from_collection(c, id)` |
| Make private / public (`P`) | "Made private · Undo" / "Made public · Undo" | `patch_entry { private: Some(previous) }` |
| Change kind | (visible: the header changes) | `patch_entry { kind: Some(previous) }` |
| Insert in essay from Common Book or the palette | "Inserted in On Idleness · Show" | `Ctrl+Z` in that essay (one undo step) |
| Essay moved to trash | "Moved to trash · Undo" | `move_path` back to the old folder, then reopen the tab |
| Rewrite that did not pass | "Couldn't rewrite this without changing its meaning." | — |

Undo is one level deep and stays available until the next verb, even after the line has gone. Each line is announced once (polite).

### 8.3 Errors, retry and states not listed per screen

Inline errors use `Alert` (quiet) with `{reason}` = `CoreError.title`, a Details disclosure for `CoreError.detail`, and Retry only when retryable. A control that cannot work right now (offline, model not running, no essay open, read-only file) stays focusable and says why in its tooltip.

---

## 9. Keyboard map

Every chord has exactly one meaning per context, and contexts that can be active together never share a chord (DESIGN §9.5's conflict test). Key-caps shown anywhere in the UI come from the bound action (`Kbd::binding_for_action`, menus' automatic shortcuts), never from literal strings, so a rebinding changes every key-cap at once.

**Decision (confirmed by the user, 2026-12-16):** Link keeps `Ctrl+K` (Word's chord, owned by richtext-editor.md) and the **command palette is `Ctrl+P`** (with `Ctrl+Shift+P` for commands only). The sidebar key-cap reads "Ctrl P" in the built app and in every Studio mockup. Print has no chord; it is reached from Export ▸ Print… and the palette.

### 9.1 Bindings

| Context | Keys | Action |
|---|---|---|
| Workspace | `Ctrl+P` / `Ctrl+Shift+P` | Search or run a command (palette) / palette with commands only |
| | `Ctrl+J` / `Ctrl+Shift+J` | Capture a thought / capture the selection as an excerpt |
| | `Win+Shift+J` (P1, system-wide) | Bring the app forward and capture |
| | `Ctrl+E` | Common Book, filter field focused |
| | `Ctrl+D` | Discuss the selection (essay) or the selected note (Common Book) |
| | `Ctrl+\` / `Ctrl+Shift+\` | Show/hide sidebar / right panel (inspector, detail, context) |
| | `Ctrl+N`, `Ctrl+O`, `Ctrl+S`, `Ctrl+Shift+S`, `Ctrl+W` | New essay, open essay, save, save as, close tab |
| | `Ctrl+Shift+T`, `Ctrl+Tab`, `Ctrl+Shift+Tab` | Reopen closed tab, next tab, previous tab |
| | `Ctrl+Alt+Right` / `Ctrl+Alt+Left` | Show the page in front on the right / left side, beside the others (side-by-side.md) |
| | `F6` | With two pages side by side: to the other one |
| | `F6` / `Shift+F6` (P1, with one page) | Move focus to the next / previous region: title strip → sidebar → page header → toolbar (essays) → main area → right panel → status bar |
| | `Ctrl+=`, `Ctrl+-`, `Ctrl+0` | Zoom the active tab: page zoom in essays, transcript text size in dialogues (90–150%) |
| | `Ctrl+Shift+Enter`, `F11` | Focus mode, full screen |
| | `Ctrl+Shift+R` (P1) | Inbox review |
| | `Ctrl+,` / `Ctrl+Q` | Settings / quit |
| Essay / RichText (richtext-editor.md §11 owns these rows) | `Ctrl+Z`, `Ctrl+Y`, `Ctrl+Shift+Z` | Undo, redo, redo |
| | `Ctrl+B`, `Ctrl+I`, `Ctrl+U`, `Alt+Shift+5` | Bold, italic, underline, strikethrough |
| | `Ctrl+K`, ``Ctrl+` `` | Link popover, inline code (no toolbar button) |
| | `Ctrl+Alt+1`, `Ctrl+Alt+2`, `Ctrl+Alt+3`, `Ctrl+Alt+0` | Heading 1, 2, 3, Normal text (unreachable on AltGr layouts; toolbar and palette remain) |
| | `Ctrl+Shift+.` | Quote (block quote) |
| | `Ctrl+Shift+8`, `Ctrl+Shift+7`, `Ctrl+Shift+9` | Bulleted, numbered, checklist (toggle) |
| | `Tab` / `Shift+Tab` in a list | Indent / outdent |
| | `Ctrl+F`, `Ctrl+H`, `F3`, `Shift+F3` | Find, replace, next, previous |
| | `Ctrl+Shift+V` | Paste as plain text |
| | `Ctrl+Shift+M` (P1) | Show Markdown source (richtext-editor.md §12.3) |
| Essay (cb-ui-editor) | `Ctrl+;`, also `Alt+I` | Insert from Common Book |
| | `Ctrl+.`, also `Shift+F10` and the Menu key | Writing actions at the caret (Save to Common Book, Discuss, Find sources; Critique P1) |
| | `Ctrl+Shift+O` | Go to heading |
| | `Alt+F10` (P1) | Move focus to the formatting toolbar (F6 also reaches it) |
| | `Ctrl+L`, `Alt+Up`/`Alt+Down` (P1) | Select paragraph, move paragraph |
| FormatToolbar | `Left`/`Right`, `Esc` | Move between controls, back to the caret |
| FindBar | `Enter` / `Shift+Enter`, `Alt+C`, `Alt+W`, `Ctrl+Alt+Enter` (replace row), `Esc` | Next / previous match, match case, whole word, replace all, close and return to the caret |
| LinkPopover | `Enter`, `Esc` | Apply, close |
| CompletionPopover (`[[`) | `Up`/`Down`, `Enter`, `Esc` | Move, insert the link, close |
| BookList (the list focused) | `Up`/`Down`, `Enter`, `Esc` | Move, open as full page, clear the filter (nothing when there is none) |
| | `E`, `I`, `Shift+I`, `D`, `A`, `T`, `C`, `P`, `M`, `R`, `Del` | Edit, insert in essay, insert as…, discuss, archive, tags, add to folio, private, mark as reviewed, find sources again, move to trash |
| | `Ctrl+Z`, `/` | Undo the last of these verbs, focus the filter |
| NoteEditor (in-place editing) | `Ctrl+Enter`, `Esc`, `Tab` | Save, cancel, move to the attribution field (quotes) |
| TagEditor / FolioPicker | `Enter`, `Backspace` in the empty field, `Esc` | Add or choose, remove the last tag, close |
| CaptureBar | `Ctrl+Enter`, `Alt+Enter`, `Enter`, `Esc` | Keep, keep and open, new line, close (draft kept) |
| | `Ctrl+Shift+K`, `Alt+C`, `Alt+P` | Change kind, remove context, private |
| Palette | `Up`/`Down`, `Enter`, `Ctrl+Enter`, `Ctrl+E`, `Esc` | Move, open, insert in the target essay, filter Common Book by the query, close |
| InsertPicker | `Enter`, `Ctrl+Enter`, `Alt+1..6`, `Up`/`Down`, `Esc` | Insert as selected, citation, each format, move, close |
| VersionHistory | `Up`/`Down`, `Ctrl+C`, `Ctrl+Enter`, `Esc` | Select version, copy, restore, close |
| KeepInsights | `Up`/`Down`, `Space`, `Ctrl+Enter`, `Esc` | Move, toggle, keep selected, close |
| RecoveredText | `Up`/`Down`, `Left`/`Right`, `Enter`, `Esc` | Move, Restore/Discard for the row, apply, keep everything for later |
| Dialogue (the dialogue tab) | `Ctrl+Shift+H`, `Ctrl+T`, `Alt+N` | Keep insights, think more deeply, next phase |
| Composer | `Enter`, `Shift+Enter`, `Esc` | Send, new line, stop the reply |
| | `Alt+1..4`, `Alt+R`, `Alt+E`, `Alt+.` | Moves, try again (last reply), edit and resend the last turn, continue |
| Message (a focused turn in the transcript) | `K`, `C`, `R`, `E`, `Up`/`Down` | Keep this, copy, try again (last reply), edit (last user turn), previous/next turn |
| ModePicker | `Up`/`Down`, `Enter` | Move, start with this mode |

Removed from the previous map: `Ctrl+1..3` for headings (now `Ctrl+Alt+1..3`, richtext-editor.md D9), `Ctrl+Shift+B` / `Ctrl+Shift+D` (Margin / Study panels no longer exist), `Space` peek in the Book list (the detail panel replaces it), `Ctrl+=`/`Ctrl+-`/`Ctrl+0` as interface zoom (now page and transcript zoom; interface size is in Settings), `S` star (Star is not in v1), `Alt+K` in Composer (now `K` in Message), `Shift+Alt+6` "own words from the original" and Inbox review's `O` (R4). `Ctrl+Shift+M` keeps richtext-editor.md's meaning (Show Markdown source, P1). In Insert, `Enter` inserts in the format selected under Insert as; DESIGN F4's and §4.18's "Enter = block quote" is superseded (§13). Built-in `Input`, `List`, `Command` and `Popover` bindings are not rebound.

### 9.2 Contexts and `CONTEXT_PARENTS`

```
Workspace                         (the workspace view; the window's main content)
├── Essay
│   ├── RichText
│   ├── FormatToolbar
│   ├── FindBar
│   ├── LinkPopover
│   ├── CompletionPopover
│   └── InsertPicker
├── BookList
├── NoteEditor
├── TagEditor
├── FolioPicker
└── Dialogue
    ├── Composer
    ├── Message
    └── ModePicker
CaptureBar, Palette, VersionHistory, KeepInsights, RecoveredText   (parent: None)
Review (P1)                                                        (parent: Workspace)
```

The contexts with parent None are hosted by dialogs. gpui-component's `Root` renders dialogs, sheets and notifications as siblings after the app content, so a key context set on the workspace element is not an ancestor of a dialog's focused element: Workspace bindings do not fire inside them, and each of these contexts binds everything it needs itself (this is why `Palette` binds `Ctrl+E`). `InsertPicker` is a `CaretPopover` rendered with `deferred` inside the essay's element tree, so it is a child of `Essay`. The conflict test treats a parent-None context as active only with itself.

### 9.3 Rules

- **Esc.** The innermost consumer handles `Esc` and stops propagation: open menu or popover → find bar → in-place editor → toolbar focus (back to the caret) → dialog. Focus mode is left by `Esc` only when nothing inside the page consumed it; `Ctrl+Shift+Enter` always leaves. BookList's `Esc` clears the filter and never switches tabs.
- **Registering chords.** Every binding is registered with `KeyBinding::load(keystrokes, action, context, false, None, keyboard_mapper)` (gpui binding.rs:51) with the platform keyboard mapper, never `KeyBinding::new`. On Windows, Shift+digit and Shift+punctuation arrive as the shifted character with Shift cleared (gpui_platform_windows keyboard.rs), so `ctrl-shift-8` bound with `new` never fires; `load` maps it to the layout's real keystroke and keeps the "Ctrl+Shift+8" display. cb-ui-kit has a test that sends each shifted chord with `cx.simulate_keystrokes` and checks the action fires.
- **Keyboard layouts.** `cb_ui_kit::keymap_conflicts` runs on the mapped keystrokes for en-US, de-DE and fr-FR. A chord that is unreachable on a layout (for example `Ctrl+;` and `Ctrl+.` on German, the `Ctrl+Alt` headings on AltGr layouts) must have an alternative chord or a palette command and a toolbar or menu path. The alternatives above (`Alt+I` for Insert, `Shift+F10`/Menu key for writing actions) exist for that reason.
- **Region cycling.** `F6` / `Shift+F6` visit only regions that are visible; in focus mode they include the title strip.

---

## 10. Motion

The mockups are static; motion uses gpui-component's `MotionTokens` defaults (theme/motion.rs: fast 120 ms, normal 180 ms, slow 280 ms; enter `cubic-bezier(0.16, 1, 0.3, 1)`, exit `(0.4, 0, 1, 1)`, move `(0.2, 0, 0, 1)`) and the values in studio-tokens.json `motion`.

| Where | Motion |
|---|---|
| Dialogs (Capture, Palette, Version history, Keep insights, Recovered text) | `DialogEntrance::FadeSlide` (dialog/entrance.rs:24), normal 180 ms in, fast 120 ms out; scrim fades with it. |
| Menus, popovers, Insert | Fade, fast 120 ms. They never move or resize anything else. |
| Right panel show/hide (user action only) | Width 0 ↔ 320/360, slow 280 ms, easing move; the page re-centres with it. Never triggered by a popover or by data arriving. |
| Sidebar collapse | Width 240 ↔ 0, 200 ms, `base::motion`. |
| Kept pill | Appears with the dialog's exit, stays 400 ms, fades out 120 ms. |
| Status-bar lines | Undo/confirmation lines stay 6 s, Info notices 8 s; fade in and out 120 ms. |
| "Show" after an insert | The inserted block flashes `#5250D833` for 600 ms. |
| Streaming text | `TextViewMotion::with_stream_fade(300 ms)` + `with_stream_fade_stagger(30 ms)`. |
| Restarted reply | The partial text fades out over 120 ms. |
| Refined text replacing the original | 120 ms cross-fade, no movement in list rows; in the detail panel the headline's height animates over 120 ms when it changes. |
| Hover and pressed states | Instant (no transition). |
| Focus mode | Chrome fades over 180 ms. |

**Reduced motion.** `Settings > General > Reduce motion` maps to `base::set_reduce_motion_preference(ReduceMotionPreference::{System, Reduce, Allow})` (gpui-base reduce_motion.rs:111); `System` follows Windows (`apply_system_reduce_motion`, :68). When reduced: dialogs appear at rest (Dialog already does this, dialog.rs test "reduced_motion_displays_every_entrance_at_rest"), stream fade is off (text appears whole per delta), panels and the sidebar snap, cross-fades and height changes are instant, the insert flash is replaced by a 600 ms static highlight, and the Kept pill shows without fading. Caret blink follows `UiSettings.caret_blink`. `UiSettings.reduce_motion` changes from `bool` to `MotionPref` (G16; old files still load).

---

## 11. Accessibility

- **Contrast** (studio-tokens.json `contrast_checks`): body prose 12.5:1, UI text 15.6:1, secondary 6.6:1, muted/placeholder 5.5:1 on the panel; the lowest text colour allowed is `#8C8C96` (4.8:1 on the highlighted option). The streaming fade ends at `#8C8C96` (its middle step was `#82828B` and is now `#8C8C96`). `#6E6E78` is used only for decorative, aria-hidden separators (3.65:1, meets the 3:1 non-text rule). White on primary 6.0:1.
- **Selection is visible without colour.** The selected note row carries a 3 x 16 px `#7B79FF` indicator at its left edge (4.7:1 against the selected fill `#1D1D31`, 5.3:1 against the panel), because the fill alone is only 1.1:1 against the panel. Version history's selected row uses its icon colour `#B9B8FF` and weight 500 as well as the fill. Settings' section nav and the sidebar's current destination use weight 500 and `#F2F2F4`.
- **Sizes.** Minimum text 12 px, with three exceptions kept from the approved boards: key-caps 11 px, tags and the sidebar search placeholder 11.5 px, and Welcome's step numbers 11.5 px 600. Body UI 13 px. Hit targets at least 24 x 24 (icon buttons 26–30 px). Interface size (Settings > General: 100–150%) scales everything; page zoom scales essays; transcript size scales dialogues (§9.1).
- **Disabled controls stay reachable.** A control that cannot act right now uses `A11yDisabledExt`: it stays in the tab order, is announced as dimmed, and its tooltip (on hover and on keyboard focus) gives the reason ("Open an essay first", "Sources are paused while you work offline").
- **Names.** Every icon-only button sets `.accessibility_label(..)`; its tooltip shows the label and the chord ("Bold (Ctrl B)"). Note rows: "{Kind}, {author, if any}, {relative date}: {text}". Dialogue turns: "You: …" / "qwen3.5:9b: …". Status dots carry text ("ready", "loading", "needs attention", "new items"). Keep insights rows include their authorship ("Your words: …").
- **Roles of cb-ui-kit components.**

| Component | Role and name |
|---|---|
| `LibrarySidebar` | `Role::Navigation`, "Library" |
| `NavRow` (destination / sub-row) | `Role::TreeItem` with expanded state / `Role::Link`; name = label; current item has `aria-current` |
| `SearchTrigger` | `Role::Button`, "Search or run a command (Ctrl P)" |
| `StudioTabs` | `Role::TabList` "Open documents"; each `Role::Tab` named "{title}" (+ ", not saved" when dotted); close buttons "Close {title}" |
| `CaptionButtons` | three `Role::Button`s "Minimize", "Maximize"/"Restore", "Close" |
| `PageHeader` breadcrumb | `Role::Navigation`, "Breadcrumb"; current item `aria-current` |
| `SegmentedTabs` | `Role::TabList` "Inspector" with `Role::Tab`s |
| `SegmentedRadio` | `Role::RadioGroup` "Insert as" with `Role::RadioButton`s |
| `FormatToolbar` | `Role::Toolbar` "Formatting" with groups (§5) |
| `FindBar` | `Role::Search` "Find in essay"; the match position is a polite live region |
| `NoteRow` | `Role::ListItem` within `Role::List` "Notes"; selected state exposed |
| `NoteDetail` | `Role::Region` "Selected note" |
| `TagEditor`, `FolioPicker`, `CaretPopover` | `Role::Dialog` (non-modal) named "Tags", "Add to folio", "Insert from Common Book" / "Link to a note"; focus trapped while open, returned on close |
| `KeptPill` | `Role::Status`; announced "Kept" |
| `StatusSlots` | two `Role::Status` regions, "Document status" and "System status" (polite) |
| `PhaseStrip` | one `Role::Group` named "Phase 2 of 4, Counterexamples" (children hidden) |
| `ModelCard` | `Role::Group` named by the model's role, with a disclosure button |
| `StatusDot` | aria-hidden; its text is part of the parent's name |
| `TopFade` | aria-hidden |

- **Focus.** Visible focus ring `#7B79FF` (theme `ring`) on keyboard focus only. Dialogs trap focus and return it to the trigger on close (Dialog behaviour; Capture restores the saved `FocusHandle`). `F6`/`Shift+F6` cycle regions (§9.1). Hover-revealed actions and hover-revealed rows ("All essays…") are also revealed while keyboard focus is inside their row or group.
- **Announcements.** `LiveRegion` (polite) for Kept, Restored, the status-bar lines of §8.2, Saved after an error, and a reply finished; streaming containers are `aria-busy` while text arrives.
- **High contrast.** When Windows high-contrast mode is on (`SystemParametersInfoW(SPI_GETHIGHCONTRAST)` at start-up, on window activation and when `observe_window_appearance` fires; DESIGN §9.7), cb-ui-kit builds a theme from the system colours with `GetSysColor` and applies it with the same install path (§3.4). P0 mapping: backgrounds and panels → `COLOR_WINDOW`; text → `COLOR_WINDOWTEXT`; muted text, borders, separators and focus ring → `COLOR_WINDOWTEXT`; selection fill and the selected-row indicator → `COLOR_HIGHLIGHT` with `COLOR_HIGHLIGHTTEXT`; links and the accent → `COLOR_HOTLIGHT`; disabled → `COLOR_GRAYTEXT`; buttons → `COLOR_BTNFACE` / `COLOR_BTNTEXT`. Every bordered surface keeps a 1 px border, fills that only separate surfaces become transparent, the focus ring is always shown on the focused element, and stream fade and the Kept fade are off. A designed high-contrast variant is P1.
- **Narrator smoke test (P1, manual):** with Narrator on, capture a note, find it in Common Book, edit its text, open Version history and restore the original, archive it and undo, insert a note into an essay, start a dialogue and keep an insight, using only the keyboard; every focused control announces a name and role.

---

## 12. Open questions for the user

1. **Palette chord — decided (2026-12-16):** the user chose `Ctrl+P` for the palette and kept `Ctrl+K` for Link. The mockups were relabelled to "Ctrl P".
2. Heading 2 and Heading 3 sizes (20/28 and 17/30 semibold) are derived; the mockups show only Title and Heading 1.
3. Insert as for the user's own notes shows "Text · Citation · Link" instead of "Quote · Citation · Link".
4. The Table view is not in v1 (the View menu offers List, Archived and Trash). Say if you want a two-column table (Note, Added) later.
5. Star is not in v1 (no glyph, no view). Say if you want "Starred" back as a View menu entry and a ⋯ check item.

---

## 13. Amendments required in DESIGN.md outside §9

DESIGN.md is the build contract, and several sections outside §9 still describe the rejected Paper/Margin UI. This document may change only DESIGN.md §9, so §9 now opens with a precedence clause ("where any other section describes UI, §9 and studio-ui.md win"), and the replacements below are listed for the owner of each section. Until they are applied, a work unit that meets a contradiction follows this document.

### 13.1 Text replacements

| DESIGN.md location | Superseded | Replace with |
|---|---|---|
| Status line (line 3) and Lineage (line 4) | "build contract" without a UI exception; "Margin and calm UX" | Add: "For the UI, §9 and docs/design/studio-ui.md take precedence over every other section." Lineage: "calm UX". |
| §1 overview diagram (line ~31) and Margin bullet (line ~45) | Library / Desk / Margin layout with Book, Nearby and Study segments | studio-ui.md §2 diagram: sidebar (Essays, Common Book, Dialogues), title strip with tabs, content panel, right panel (inspector / detail / context), status bar. |
| F1 | "card appears at the top of the Margin's Book list with a queued glyph" | "The note appears at the top of Common Book's Today group with its original text; nothing marks it as queued (studio-ui.md §4.2)." |
| F2 | "Check nuance" badge; the entry page shows the original "as jotted" and revisions with a word diff | "The current text is the note. A flagged rewrite is never shown; it is listed in Version history as "AI rewrite (not used)". The original is reachable only through ⋯ → Version history (studio-ui.md §6). No diff." |
| F3 | Margin search (`Ctrl+E` there), Cards / Table views, facet-count chips, `Space` peek, "Esc returns focus to the essay caret" | "Common Book is a tab with one-line rows grouped Today / This week / Earlier, a detail panel for the selected note, views in the sidebar (All notes, Inbox, Quotes, Thoughts, Questions, Folios) and the View menu (Archived, Trash), and a filter field (`Ctrl+E`). No counts, no Table in v1. Esc clears the filter." F3's Inbox review (P1) loses `O` and must not show the original next to the current text. |
| F4 | "From the Margin, `I` inserts at the essay's stored caret"; Insert Enter = block quote | "`I` in Common Book, the detail panel's Insert in essay and the palette's `Ctrl+Enter` insert into the most recently focused essay tab at its stored caret, in the default format for the kind, and the status bar says "Inserted in {essay} · Show". In the Insert popover Enter inserts in the format selected under Insert as." |
| F5 | Study segment; `Enter` starts in the Margin, `Ctrl+Enter` as a Desk tab; the picker holds Challenge, Use my book and Think deeper | "Discuss starts the dialogue at once in the recommended mode, in a dialogue tab; the mode is changed with the mode button; Challenge, Think more deeply and the deep model are in ⋯; Use my book is in the context panel. Prewarm on intent: hover or focus on Discuss, the mode menu, `Ctrl+D`, opening Capture." |
| F6 | Keep this pre-fills Capture for every turn | "Keep this on a user turn pre-fills Capture (kind Insight); on an assistant turn it saves through `save_insights` with model authorship. Keep insights… opens the dialog of studio-ui.md §4.10." |
| F7 | "Nearby" segment | "the inspector's Related list (studio-ui.md §4.1)". |
| F8 | Critique drawn as `RangeDecoration` Frames in the Margin | "Critique (P1) appears as the inspector's Comments segment with underlined words (studio-ui.md §4.11)." |
| F9 | (first run) | Add the Welcome consent switches, disk-space and Ollama-version states, and "calibration never asks during first run" (studio-ui.md §4.9, G25). |
| §2.1 rows | tree-sitter Markdown editor, `Ctrl+1..3`, `Ctrl+Shift+M` preview, Snapshots "Diff view", external change "Compare", "minimum 13 px text", panel resizing in the palette | Per richtext-editor.md and studio-ui.md: WYSIWYG editor; `Ctrl+Alt+1..3`; `Ctrl+Shift+M` = Show Markdown source (P1); snapshots show text and restore (no diff); external change Reload / Keep mine; minimum text 12 px (key-caps 11, tags and search placeholder 11.5); no resizable panels in v1. |
| §2.2 rows | "Check nuance" badge; Margin with Cards and Table (`DataTable`, facet counts), peek, entry page; status glyphs; star | "Flagged rewrites are not shown (Version history only)"; "Common Book list + detail panel + full page; no Table in v1"; "no status glyphs: background work is one status-bar line"; star removed from v1. Near-duplicates: one line in the detail panel. On-demand rewrite styles: ⋯ → Rewrite ▸. |
| §3.1 crate comments (lines ~245–255) | `cb-ui-book`: MarginView, Book list/table, Nearby; `cb-ui-dialogue`: StudyView; themes Paper, Ink | `cb-ui-book`: BookView, NoteListView, NoteDetail, TagEditor, FolioPicker, CaptureBar, VersionHistoryDialog, inspector Related; `cb-ui-dialogue`: DialogueView, ModePicker, HarvestDialog (Keep insights); themes: Studio Dark. |
| §4.1 types | `ThemeChoice { Paper, Ink, Sepia, Contrast, System }`; `UiSettings.reduce_motion: bool`; `TabState.kind` "essay\|entry\|dialogue\|settings" | As studio-api-gaps.md G16: `ThemeChoice::StudioDark` (default; old values map to it), `MotionPref` (reads old booleans), `TabState.kind` adds `book`; Settings and Common Book tabs are singletons. |
| §4.13 `cb_text::word_diff` (line ~1686) | "for the inline word diff on the entry page" | Remove from the UI's needs (the gate may keep it internally). |
| §4.16 `snapshot_text` comment (line ~2071) | "Diff view and restore" | "Preview and restore". |
| §4.18 UI crates (lines 2222–2377) | `ToggleLibrary`, `ToggleMargin`, `ToggleStudy`, `WidenLibrary`, `NarrowLibrary`, `WidenMargin`, `NarrowMargin`, `PeekSelected`, `StarSelected`; `widgets::{status_glyph, stage_strip, faith_badge, entry_card}`; Paper/Ink/Sepia/Contrast registration and `Theme::apply_config`; `PreviewView`; `library::LibraryView`; `MarginView`; `BookTableView` (facet counts); `StudyView`; `EssayView` over `EditorState`; `icon_assets!` list; `CONTEXT_PARENTS` | Actions `ToggleSidebar`, `ToggleRightPanel`, `EditSelected`, `MarkReviewedSelected`, `UndoBookVerb`, `CommandPalette`, `FocusNextRegion`/`FocusPreviousRegion`; widgets module reduced to `kind_icon`, `relative_date`, `NoteRow`; theme install per studio-ui.md §3.4; views `BookView`, `NoteListView`, `NoteDetail`, `TagEditor`, `FolioPicker`, `VersionHistoryDialog`, `InspectorPanel`, `HarvestDialog`, `DialogueView`, `ModePicker`, `TitleStrip`, `LibrarySidebar`; `EssayView` over `RichTextView` (richtext-editor.md §12.1); icon list = studio-ui.md §3.3 served by `CbAssets` with per-size stroke files; `CONTEXT_PARENTS` = studio-ui.md §9.2. |
| §6.2 R2 (line ~2713) | "Active means the Study segment or a dialogue tab" | "Active means a dialogue tab is focused or `Attention::{Composing, AwaitingReply}` is set (studio-ui.md §4.7)." |
| §8.5 display rule (line ~3132) and "Check nuance" (line ~3129) | "The original is always visible beneath it… Flagged refinements are shown below the original with the Check nuance badge"; the Diff view paragraph (line ~3134) | "The current text is the refinement when its status is ok and the kind is not verbatim; otherwise the original. Flagged and rejected rewrites are never shown; flagged ones are listed in Version history as "AI rewrite (not used)" and can be restored. Quotes and excerpts always show their original; a gloss is an annotation, shown at most as one "In other words" line in the detail panel, never a version. The original appears only in Version history." Delete the Diff view paragraph. |
| §8.10 status display | per-entry status glyphs and stage strip | "Status is not shown per entry. The status bar shows "Researching N notes" (N ≤ 3, else "Researching notes"); a failed stage that the user can act on is a Warning notice (studio-ui.md §8.1)." |
| §11 recovery (line ~3530) | "resolved in a Diff dialog" | "resolved in one Recovered text dialog for all documents (studio-ui.md §4.11): Restore all / Discard all / per document." Add: "`llm_audit` and the logs can be cleared from Settings > Privacy (G28)." Notices: routing per studio-ui.md §8.1. |
| §12 tests | (no UI-rule tests) | Add: a CI grep that fails on `Badge::`, `diff::Diff`, `DiffState`, `faith_badge`, `status_glyph`, `stage_strip` and `.facets(` in `ui/**`; `keymap_conflicts` on mapped keystrokes for en-US, de-DE, fr-FR; a `simulate_keystrokes` test per shifted chord; `Theme::font_size == 16 × ui_scale` after install; every used icon resolves at every used size; FakeCore: a Quote never gets a model-text headline, `system_status()` never loads a model, `restore_version` of an older original appends nothing. Extend the Narrator test as in studio-ui.md §11. |
| §13 work units (lines 3747–3763) | ui-kit: Paper/Ink/Sepia themes, TitleBar; ui-editor-files: recovery "(Diff)", "Reload / Keep mine / Compare"; ui-book: entry page with original always visible, headline rule, diff, DataTable with facet counts, Nearby; ui-dialogue: Study segment; integration: TitleBar, `h_resizable`, Margin | ui-kit: Studio Dark install (§3.4), fonts, CbAssets icons, LibrarySidebar, TitleStrip, StudioTabs, CaptionButtons, StatusSlots, notice routing (§8.1), undo lines (§8.2), keymap tests. ui-editor-files: Recovered text dialog, Reload / Keep mine, read-only bar, trash with Undo. ui-editor-library: Notes used here, recent essays with missing-file handling. ui-book: list + detail panel + full page (§4.2), editing, Archived/Trash, TagEditor, FolioPicker, Version history (§6), Capture (§4.4), Insert (§4.6), inspector Related (§4.1). ui-dialogue: §4.7 and Keep insights (§4.10). ui-settings: §4.8 and Welcome (§4.9). integration: workspace shell of §2, tabs and navigation (§2.5), no resizable panels. Acceptance = the review tests of §1 plus the §12 tests above. |
| §14 risk 18 (line ~3788) | "soft violations only flag ("Check nuance")"; "the original always stays visible" | "soft violations keep the original as the text; the original is always reachable through Version history". |
| Appendix A (lines ~3805, 3818–3819) | "ok / flagged / rejected UX; headline leads only when ok", "DataTable with sortable columns and facet counts" (resolved in "§9.2 Book, F3"), "critique Frames", "focus mode via fade_out" | "headline rule per §8.5 as amended; flagged rewrites only in Version history", "Common Book list and detail panel (studio-ui.md §4.2); no Table in v1", "critique as inspector Comments (P1)", "focus mode per studio-ui.md §2.1". |

### 13.2 richtext-editor.md

| Location | Note for its owner |
|---|---|
| §3.3 atoms "paint as a chip" | Citation atoms paint as plain muted text in the short cite form, or nothing after a quote attribution (studio-ui.md §4.1); the key appears only in the hover. |
| §11 keymap | Register shifted chords with `KeyBinding::load` (§9.3); `Ctrl+Shift+M` = Show Markdown source (P1) is the meaning of record. |
| §12.3 citation hover | Tooltip copy as in studio-ui.md §4.1. |

### 13.3 CI check for the user's rules

`ui/**` may not contain `Badge::`, `diff::Diff`, `DiffState`, `faith_badge`, `status_glyph`, `stage_strip` or `.facets(`. The check is a plain text search in the workspace test suite and fails the build.

---

## 14. Review resolutions

Two reviews of the first version of this document (2026-12-16): a UX and flow review (findings U1–U25) and a gpui-kit technical review with a theme check (findings T1–T19). Every finding was checked against the mockups, DESIGN.md and the gpui-kit 1.0.0 sources. "Accepted" means the fix was applied as proposed; "accepted with changes" means the problem was fixed in a different way, given in the row.

### 14.1 UX and flow review

| # | Finding | Resolution | Where |
|---|---|---|---|
| U1 | DESIGN.md outside §9 still requires the rejected UI | **Partly applied.** DESIGN §9 now opens with a precedence clause; every superseded passage and its replacement is listed for its owner (this subagent may edit only §9); the CI check was added. | DESIGN §9 intro; §13 |
| U2 | Notes cannot be edited | Accepted. In-place editing (⋯ Edit text, `E`, double-click), Ctrl+Enter / Esc / commit on blur, failure line, attribution editing, Change kind ▸. Saves through a new atomic `edit_text` (G23) so an automatic rewrite never replaces what the user typed. | §4.2; G23 |
| U3 | No undo, Archived or Trash | Accepted. `Ctrl+Z` inverse calls, 6 s status lines, View menu Archived / Trash with Restore and "Deleted for good after…", selection moves on, essay trash with Undo and Open trash folder. | §4.2, §4.1, §8.2; G21 |
| U4 | No routing for notices and `CoreError` | Accepted with one change: a non-fatal panic is an Info line plus Recent messages (with Show logs), not "needs attention", because the footer dot speaks only about the local AI. `{reason}` = `CoreError.title`; detail behind Details; Retry only when retryable; R5's exception widened to "errors that need a decision". | §8.1, R5 |
| U5 | Keep insights has no screen | Accepted. Dialog of §4.10; Keep this split by author; Capture kind menu and cycle include Insight and Reference; `Gem` / `BookMarked` icons. | §4.10, §4.7, §4.4, §3.3 |
| U6 | Status bar hides failed saves | Accepted. Two slots with priorities; a failed save of any essay wins the left slot on every screen; the missing system lines were added. | §2.4 |
| U7 | Insert in essay: no target, format or confirmation | Accepted. Most recently focused essay, named in the tooltip; disabled-focusable without one; default format per kind; Shift+I / Alt-click "Insert as" menu; "Inserted in… · Show"; Esc never switches tabs; Insert removed from dialogue turns, so no `InsertTarget::Turn`. | §4.2, §4.5, §4.7, §8.2 |
| U8 | Refinement edge cases | Accepted. Near-duplicate line, Rewrite ▸ (non-verbatim kinds), "AI rewrite (not used)", verbatim kinds always show the original, gloss as one "In other words" line and never a version. | §4.2, §6; G1 |
| U9 | Star, private, tags, folios unspecified | Accepted with a choice: Star is dropped from v1 (question 5). Private label with lock; TagEditor; FolioPicker; folio Rename / Delete; only manual folios listed; "Notes used here" on essays. | §4.2, §2.2, §4.1; G22 |
| U10 | `set_attention` and `prewarm` not wired | Accepted. Attention calls, prewarm triggers, waiting-reason markers (structured by G24), Restarted fade, ForeignModel Alert, RefinementStreaming ignored, 120 ms height animation. | §4.1, §4.7, §4.2; G24 |
| U11 | Tab and navigation model incomplete | Accepted. `book` tab kind and singletons, destination click rules, empty workspace, Untitled naming, dirty dot rule, close and quit prompts, Closing overlay, trashed and missing files. | §2.5, §2.2; G16 |
| U12 | Insert popover shifts the layout | Accepted. The inspector is left alone; the popover floats in the deferred layer. Studio-Insert's comment was corrected. | §4.6; mockup |
| U13 | Missing states | Accepted. Rows with copy added to every screen's state table (Write, Common Book, Insert, Dialogue, Settings, Welcome, Keep insights). | §4 |
| U14 | Keyboard map defects | (a) key-caps from `Kbd::binding_for_action` everywhere: accepted; asking the user and relabelling the mockups: **deferred** (question 1; this subagent cannot ask). (b) `Message` context: accepted, without `I` (no insert from turns). (c)–(i): accepted (F6, Palette `Ctrl+E`, full `CONTEXT_PARENTS`, Esc rule, per-layout test with alternatives, `Ctrl+Shift+M` = Show Markdown source, Enter = selected format). | §9 |
| U15 | Accessibility gaps | (a) selection indicator: accepted (3 px bar, mockups updated). (b) minimum text: **accepted with changes**: 12 px minimum and key-caps 11 px (mockups fixed from 10.5 px), but tags, the search placeholder and Welcome's step numbers stay at 11.5 px as in the approved boards. (c)–(i): accepted (fade ends at `#8C8C96`, row names, `A11yDisabledExt`, roles table, system-colour high-contrast mapping, transcript zoom, reveal on keyboard focus). | §11; tokens; mockups |
| U16 | Surfaces named but not specified | Accepted with small changes: find bar, link popover, `[[` popover, citations (muted cite-style text, invisible after an attribution, key in hover only, instead of a superscript), footnotes (P1), Critique as inspector Comments (P1), model advisor (G27), deep model / Steer / Reply length in ⋯, thinking row, state card, Discuss starts at once. | §4.1, §4.7, §4.8, §4.11 |
| U17 | UI calls missing from CoreApi | Accepted. G19 `export_dialogue`, G20 `seed_entry`, G21 canonical archive, "Not relevant" = `set_resource_state(Dismissed)`, `facets()` banned by the CI check. `InsertTarget::Turn` not needed (U7). | §13.3 |
| U18 | Welcome lacks consent and first-run states | Accepted with one change: the two opt-in switches (off, exact §7.3 wording), `consent_version`, OpenAlex key later, missing states. Calibration never asks during Welcome, but it does **not** ask later at idle either: an automatic calibration that would need to ask is skipped and Settings offers "Measure now" (G25). An unprompted question at an idle moment would break R5. | §4.9; G25 |
| U19 | Inbox has no explicit done | Accepted (first option). Mark as reviewed (⋯, `M`), Mark all as reviewed (Inbox context menu, palette; G26) with Undo. Reading does not mark reviewed. | §4.2, §2.2, §8.2 |
| U20 | Internal words in Settings | Accepted. Renamed rows; speed as a phrase with the figure in a tooltip (mockup updated); Privacy rows for model requests and logs (G28). | §4.8; mockup |
| U21 | Recovery, external change and snapshots inconsistent | Accepted. One Recovered text dialog; no Compare or Diff; snapshot rows show time only. DESIGN passages listed in §13. | §4.11, §4.1, §13 |
| U22 | Spec differs from the mockups | Accepted: the spec now follows the mockups for every item listed; Sparkles, PenLine, Maximize2, MessagesSquare added; R4's sparkle ban scoped to note rows and note text. | §1 R4, §2.2, §3.3, §4 |
| U23 | Numbers and the Table view | Accepted. R3 lists every allowed number; "Researching notes" above three; Table view deferred (question 4). | §1 R3, §2.4 |
| U24 | Title strip can lose its drag area | Accepted. 48 px reserve, overflow before it; strip shown on F6 focus and Alt+Space in focus mode. | §2.1, §2.3 |
| U25 | Side door to the original | Accepted. `Shift+Alt+6` and Inbox review's `O` dropped. | §4.6, §4.11, §9 |

### 14.2 Technical review

| # | Finding | Resolution | Where |
|---|---|---|---|
| T1 | `font.size` 13 sets rem 13 | Accepted. Theme `font.size` 16 × Interface size; root text 13 px; explicit pixel sizes; test. | §3.4; theme JSON; tokens |
| T2 | Gloss in G1 | Accepted. Glosses excluded; `UserEdit` mapped; `Distilled` listed and restorable; verbatim kinds list originals only and `restore_version` refuses others; FakeCore test. | G1; §6 |
| T3 | Restoring an older original appends a misattributed version and re-runs stages | Accepted (preferred option): `HeadlinePref::OriginalVersion(u32)`; restore moves a pointer, appends nothing, runs no stage. | G1; §6 |
| T4 | `TabBar::pill()` paints the selected tab in primary | Accepted. `StudioTabs` on `base::Tabs` / `base::Tab`. | §2.3, §3.1 |
| T5 | `Tab::icon` is icon-only | Accepted (moot after T4): icon, label and close are children of `base::Tab`. | §2.3 |
| T6 | Shifted chords never fire with `KeyBinding::new` | Accepted. `KeyBinding::load` with the platform mapper; conflict test on mapped keystrokes; `simulate_keystrokes` test. | §9.3 |
| T7 | `Sidebar` shell cannot produce the layout | Accepted. `LibrarySidebar`; collapse animated with `base::motion`. | §2.2, §3.2 |
| T8 | `SidebarMenuItem` forces height and active fill | Accepted. `NavRow` for every row; `SidebarMenuItem` dropped. | §2.2 |
| T9 | Icon stroke and missing icons | **Accepted with a correction.** build.rs copies the §3.3 set and serves it through `CbAssets`; resolve test; wording fixed. The stroke is not rewritten to 1.5: usvg 0.49 has no non-scaling stroke, so 1.5 in a 24-unit box draws 1.0 px at 16 px. The build writes `1.5 × 24 / size` per nominal size, which matches the mockups' 1.5 px on-screen stroke. | §3.3 |
| T10 | Insert as is a toolbar of toggles | Accepted. `SegmentedRadio` on `base::RadioGroup` / `base::Radio`. | §3.1, §4.6 |
| T11 | `TabBar::segmented()` selected colour | Accepted. `SegmentedTabs` on `base::Tabs`. | §3.1, §4.1 |
| T12 | `model_offers` would need network | Accepted. Static size table; pure local call; real size from the pull stream. | G4 |
| T13 | Readiness probes and quiet calibration could evict foreign models | Accepted. Readiness is passive; automatic calibration never asks and skips when the gate would ask; explicit calibration goes through the gate; FakeCore test. | G3, G25; §4.9 |
| T14 | Theme install sequence | Accepted. `ThemeRegistry` → `dark_theme` → `Theme::change(Dark, None, cx)`; never `sync_system_appearance`; JSON comment fixed; DESIGN §4.18 listed in §13. | §3.4; theme JSON |
| T15 | Toolbar sizes and hover colours | Accepted for sizes and Button hover (explicit 30 px; `ButtonVariant::Custom`). **Not changed:** Toggle hover stays the kit's accent `#1F1F35` (Toggle is not `InteractiveElement`); the difference from `#1A1B20` is 1.05:1 and invisible in use. | §3.1, §5.1 |
| T16 | Chrome offsets assume 34 px | Accepted for sheets (40), notifications (56) and the sidebar header drag area. **Not changed:** Dialog's 34 px dismiss band; a click in the strip's lowest 6 px closing a dialog behaves like any click outside it. | §2.3, §3.4 |
| T17 | Settings and enum compatibility, G10/G15 details | Accepted. `MotionPref` reads booleans; every match site listed; G10 position as heading index plus char offset; G15 TTL cache, `NotFound`, `record_insertion` without an entry. | G10, G15, G16 |
| T18 | Fonts not installed | Accepted. Inter, Source Serif 4 and Cascadia Mono bundled and registered; fallbacks named. | §3.4; tokens |
| T19 | Kit values that cannot be produced | Accepted. Switch Medium 36 x 20 (mockups updated); top fade overlay; custom breadcrumb; per-instance Kbd style; `PressEnter { secondary, .. }`; `accessibility_label` on every icon-only button. | §3.1, §4.6, §4.7 |
| Theme check | Parse passed; `font.size` 13 and `is_default` ignored | Applied with T1 and T14; the `tab.*` and `tab_bar.segmented.*` colours stay in the JSON but are not used by `StudioTabs` / `SegmentedTabs` (noted there). | theme JSON |

### 14.3 Mockup changes (Studio-*.dc.html, re-rendered and checked)

- Sidebar search key-cap 10.5 → 11 px on every screen with a sidebar (label still "Ctrl K", question 1).
- Selected note row: 3 x 16 px `#7B79FF` indicator (Studio-Book, Studio-History, Studio-Command).
- Studio-Dialogue: "Insert into essay" removed from turn actions; Use my book switch 36 x 20.
- Studio-Settings: Embedding switch 36 x 20; Speed reads "Fast enough for conversation" (figure in the tooltip).
- Studio-Insert: the note now says the popover floats above the inspector and never changes it.
- Studio-Command: the footer hint names the target essay ("Ctrl Enter Insert in On Idleness").
- Studio-Book, Studio-History, Studio-Command: the detail panel's "Insert in essay" button now carries the `I` shortcut and the tooltip "Insert in On Idleness (I)" (it was marked with the essay's `Ctrl+;`).

### 14.4 Rejected or deferred, with reasons

1. **Relabelling the approved mockups for the palette chord (U14a):** done after the user chose `Ctrl+P` on 2026-12-16; every Studio mockup's sidebar key-cap now reads "Ctrl P".
2. **Editing DESIGN.md outside §9 (U1):** not done here because only §9 is owned by this task; replacements are listed in §13 and §9 carries the precedence clause.
3. **12 px for every text (U15b):** tags, the search placeholder and Welcome step numbers keep 11.5 px from the approved boards; key-caps are 11 px.
4. **Non-fatal panic as "needs attention" (U4):** routed to Info and Recent messages instead; the footer dot is reserved for the local AI's state.
5. **Calibration asking at the first idle moment (U18):** skipped instead, with "Measure now" in Settings; an unprompted question breaks R5.
6. **Icon stroke rewritten to 1.5 (T9):** corrected to per-size values so the on-screen stroke is 1.5 px as in the mockups.
7. **Star as a menu check and Starred view (U9 option):** Star dropped from v1 (question 5).
8. **Toggle hover `#1A1B20` (T15):** kit accent `#1F1F35` accepted; not settable per instance.
9. **Dialog dismiss band at 40 px (T16):** left at 34 px; harmless.
10. **Table view behind View (U23 option):** deferred from v1 (question 4).
11. **`I` (insert) in the Message context and `InsertTarget::Turn` (U14b, U17):** not added, because inserting turns was removed (U7).
12. **Undo for Merge (U8):** Merge is confirmed in an alert first instead of offering Undo, because merging rewrites links and versions and has no cheap inverse.
