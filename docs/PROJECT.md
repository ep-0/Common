# Common: the project, for whoever goes on with it

Written 2026-12-21 for an agent or developer who has the files and nothing else. It says what the program is, what is in and out
of scope, how it is built, how to work on it safely, and what is left. When this page and the code disagree, the code is right:
correct this page.

Contents: [1 In short](#1-in-short) · [2 Scope](#2-scope) · [3 Rules of the product](#3-rules-of-the-product) · [4 Working on
it](#4-working-on-it) · [5 How it is built](#5-how-it-is-built) · [6 Data and files](#6-data-and-files) · [7 How the main things
work](#7-how-the-main-things-work) · [8 The window](#8-the-window) · [9 Tests](#9-tests) · [10 Conventions](#10-conventions) · [11
What is left](#11-what-is-left) · [12 Traps](#12-traps) · [13 Other documents](#13-other-documents)

## 1 In short

**Common** is a native Windows writing app for people who write essays, mostly philosophy. It joins three things:

- an **essay editor** (what you see is what you get, saved as plain Markdown files);
- a **commonplace book** ("Common Book"): thoughts and quotations caught quickly. A language model on the same PC rewords each
  thought, always keeping the original, and suggests a few things to read about the idea;
- **dialogues** in which the model questions, objects and clarifies, and never writes the essay.

Around them: book lessons, a reader for PDF and EPUB books beside the essay, two pages side by side, backups.

It is Rust throughout (edition 2024, Rust 1.100.1, MSVC), about 184,000 lines and 50,000 more of tests, in 23 library crates, 3
window crates, one binary and one tool (`xtask`). The window is drawn with gpui (`gpui-kit =1.0.0` over `gpui 0.3.0`); there is no
web view but for YouTube's own player in a video tab (§7.6) and the web pages and PDFs of a lesson (§7.8). The model is Qwen, run by [Ollama](https://ollama.com) on the same PC. Nothing of the person's writing goes to an online
model.

**State:** working and in daily use by one person, installed as a commercial app would be (§4). The history is on the git branch `master`, and since 2026-12-21 also in a private repository on GitHub. What is not
pushed is only in this folder: look at `git status` before any `stash`, `reset` or `clean`. Not on sale: no installer, signature or
updates (§11).

**Names.** The product is *Common*. *Common Book* is only its notes section. The repository folder, some comments and
`docs/DESIGN.md` still use "Common Book" for the whole. The product's name is set in one place, `crates/cb-types/src/brand.rs`.
"The person" in comments and documents is whoever uses the app.

## 2 Scope

### What it does

| Part | What the person can do |
|---|---|
| Essays | Write in a WYSIWYG editor with a toolbar; title, three heading levels, lists, quotes, links, footnotes, a bibliography (Chicago, MLA, APA); find and replace; spell check that knows words of philosophy; focus mode and paragraph focus dimming; quiet per-essay word target; folders on disk; version history; trash with undo; export to Word and PDF, print |
| While drafting | Mark a gap and come back to it; put passages aside; write remarks in the margin; number premises that renumber themselves; follow one word through the essay; write the argument out in steps; keep objections until answered; leave a line on where one stopped; see what one has written about this before |
| Common Book | Catch a thought from anywhere (Ctrl+Alt+J, over any program); quotations recognised with their source and never reworded; reworded notes with the original one click away; tags, related notes, further reading; pinned notes kept at the top; an inbox gone through one at a time; pair two unrelated notes side by side to spark a new essay or dialogue; questions that gather the notes that bear on them |
| Dialogues | six ways of talking (open, Socratic, devil's advocate, steelman, clarify, critical reader of the essay; the code knows nine more that are not offered, but stored dialogues may use them); four steps of how long the model may think; replies shown only when complete; points kept as notes or objections |
| Lessons | Study a book chapter by chapter from a lesson file: Descartes' *Meditations*, *Gödel, Escher, Bach*, Hegel's *The Phenomenology of Spirit*, Steinbeck's *East of Eden*, and Liu Cixin's *The Three-Body Problem* are included; others can be added from a file or the clipboard. Or follow a **course** lesson by lesson: watch, read, check yourself, with the video or text beside a page for notes that has its headings already. Two on physics are included: *Getting ready for physics* (12 lessons) and *Mechanics*, along MIT 8.01SC (51 lessons in 12 weeks) (§7.8) |
| Books beside the essay | Open a PDF or EPUB; quote selected words into the essay with a proper footnote (page, or Stephanus/Bekker number for Plato and Aristotle, or "bk. VII"); mark passages, keep them in Common Book, or discuss them; go from a quotation back to its page; read scanned pages with Windows' own text recognition |
| Videos beside the essay | Open a local video file (`Ctrl+Alt+V`, command palette, or drag-and-drop) or a YouTube video by its link (`Ctrl+Alt+Y`, command palette) beside an essay or notes; automatically pause playback when typing in the other pane or Quick Capture and resume with a short rewind after typing pauses (all customizable in Settings → Video); each paragraph begun meanwhile gets the time in the video in the right margin, and a click on it plays the video from there (§7.7); insert `[m:ss]` timestamps into the open essay (`Ctrl+Alt+T`) with clickable timeline bookmarks, keep timestamped notes in Common Book, and control playback from any pane (`Alt+Space`, `Alt+Left`/`Alt+Right`) |
| The whole | Two pages side by side; dark and light look, four text sizes; daily backups and restore; reopens where one left off; one copy at a time |

### What it does not do, by decision

- **It never writes or continues the essay.** The model asks, objects, rewords *notes* and suggests reading.
- No "improve this" buttons, AI badges or chat box on every page. No scores, statistics, streaks or graph of notes.
- No accounts, cloud or collaboration in the first version.
- **Turned down; do not propose again** (numbers as in `docs/TODO.md`): 28–34 (suggestions while revising, suggestions of sources
  while writing), 39 logic and Greek symbols, 40 honest quotations, 46 notes as plain files, 47 Zotero and BibTeX, 48 a book from
  essays, 49 LaTeX, 50 blind review.
- **Videos from other sites than YouTube, and downloading any:** not now. The person said "Just YouTube for now" (2026-12-21).
- **Not chosen, or only if people ask:** 18 reading aloud, 19 British spelling and other languages, importing notes, a phone app.
  `docs/TODO.md` also has a paragraph "Looked at and left out": read it before proposing anything.
- **Built and taken out:** 25, a one-line summary of each paragraph. The local models got 5 to 7 of 12 hard paragraphs right and
  sometimes reversed a claim. Do not bring back model summaries of the person's own argument.

## 3 Rules of the product

These came from the person the app is for and have been confirmed many times. A change that breaks one is wrong even if it works.

1. **It is to feel like commercial software: calm and uncluttered.** Panels are closed until asked for. No badges, and no counts
   but an essay's words. Hovering shows only a button's name or a tab's whole title, never information. One thought per line of
   interface text, in plain words and sentence case.
2. **The words are the person's.** The original of a note is never lost or changed. A quotation's words are never altered beyond
   mending line breaks. Rewordings are checked against the original (§7.1). Reworded and original are not shown as a comparison;
   the original is under ⋯ → Version history.
3. **If the model cannot do something reliably, leave the feature out** rather than patching around it. Try anything new that
   touches the person's meaning on the real model, with hard examples, before promising it.
4. **"Further reading" is about the idea, not evidence for the note.** Mostly philosophy, metaphysics first; three good readings
   rather than twelve; none when nothing fits. Never a harmful, pirated or doubtful link (§7.2).
5. **The app must be worth using with the AI switched off.**
6. **Stop only what was started.** On closing, the app unloads the models it loaded and stops Ollama only if it launched it.
7. **Never lose words.** Anything that could must have a test.
8. *Gödel, Escher, Bach* is in copyright: its lesson quotes nothing, and nothing from it may be added. The courses only link to
   what others teach; goals, questions and answers are in our own words.

The test for any new idea: *does it help someone think or write, and can they ignore it when they don't need it?*

## 4 Working on it

Use **PowerShell**. In Git Bash, `link` hides the MSVC linker and builds fail. The toolchain is pinned in `rust-toolchain.toml`.
Build only through `cargo.ps1`: it refuses while the person's game runs.

```powershell
tools\scripts\cargo.ps1 "check --workspace --all-targets"   # does it compile
python tools\scripts\all_tests.py                      # every test; prints a total and the failures
tools\scripts\cargo.ps1 "run -p cb-ui-screens --example prototype"   # the window on made-up data: no disk, no Ollama
tools\scripts\cargo.ps1 "build -p common --release"       # the app: target\release\common.exe
tools\scripts\quiet_trial.ps1                           # starts and closes that build twice, unseen, on a throwaway library
```

`tools\scripts\`:

| Script | For |
|---|---|
| `cargo.ps1 "<cargo arguments>" [-Log name] [-Jobs 5]` | Any cargo command, `xtask` too, at low priority with few jobs; refuses while the person's game (`cs2`) runs; full output in `target\logs` |
| `all_tests.py [part of a name]` | Every test, several programs at a time: a minute once built, where `cargo test` takes six. With a name, only those programs. Do not test one crate with `-p`: that builds everything anew with other features |
| `quiet_trial.ps1 [-Exe path] [-Keep]` | A release build on a hidden desktop with `CB_HOME` set to a throwaway folder. With a new migration, run it first with `-Exe dist\Common.exe` and then with `-Keep`: the new build then opens a library the old one made (it holds no notes, so test filled tables in `cb-store/src/tests/schema.rs`) |
| `shots.ps1 -Look light -Screens "essay","book+"` | Pictures of screens from the example, without a window. It does not build: run `cargo.ps1 "build -p cb-ui-screens --example prototype"` first, after every change, or it shows the old one |
| `trials.ps1` | The trials on two real books (§9) |

**Installing** (since 2026-12-21) is `tools\scripts\cargo.ps1 "xtask install"` while the app is closed. It builds the release,
puts it at `%LOCALAPPDATA%\Programs\Common Desktop\Common.exe` and makes the Start Menu entry "Common"; `xtask install
--uninstall` takes both away and leaves notes and essays. First copy the installed one to `dist\previous\`. Do it in the person's
own terminal, not in the shell of an agent inside the Claude desktop app: that shell has a private copy of these folders. (Until
then the app was `dist\Common.exe`, started from there.)

**Going back after a new migration** takes more than the old program, which refuses a database that a newer one has migrated. With
the person's yes: in the new app, Settings → Backups → the one marked "Before an update" → Restore → "At the next start" (not
"Restart and restore": that starts the new build, which migrates again). Close it, put the old program back and start that. It
restores first and adds the thoughts caught since; dialogues and remarks made since stay only in the backup it makes on the way.
If the new app does not open, write `restore-next.json` in the data folder yourself:
`{"backup":"pre-migration-v12.sqlite3","at":"2026-12-21T12:00:00Z"}`. Never swap the database file by hand: a `-wal` file left
beside another database destroys it.

**The person's real notes** are in `%APPDATA%\Common` and `%LOCALAPPDATA%\Common`, their essays in `Documents\Common Book`. Never
test on them. Set `CB_HOME=<empty folder>` and the app keeps everything under it.

**Ways of working that were agreed:** build a batch of changes with compile checks only, then run the tests once and fix what
fails; finish one piece before starting the next; commit only when asked; ask before large, costly runs; never install over a
running app; never build while `cs2` runs; close only processes you started, by their id.

## 5 How it is built

```
app/common            the program: startup, one copy at a time, global shortcut, shutdown
  ui/cb-ui-screens    every screen            ┐
  ui/cb-ui-richtext   the editor's view       │ gpui lives only here and in app/
  ui/cb-ui-kit        shell, theme, workspace ┘
      │  Arc<dyn cb_api::CoreApi>: the only way from the window to the core
  crates/cb-core      the real core (crates/cb-api has a fake one for tests and the example)
      ├─ cb-enrich, cb-dialogue, cb-semantic   what is done with the model
      ├─ cb-llm → cb-ollama, cb-ollama-host    scheduling, HTTP, starting and stopping Ollama
      ├─ cb-prompts, cb-faithful               prompts; the check that a rewording says the same
      ├─ cb-scholar, cb-rank                   finding and choosing further reading
      ├─ cb-docs                               essays on disk, citations, export
      └─ cb-store, cb-settings                 SQLite; settings, folders, keys
  crates/cb-text, cb-types                     pure text functions; plain data
  crates/cb-richtext, cb-spell, cb-pdf, cb-epub, cb-ocr   used by the window directly
```

`cargo xtask check-dag` enforces the layers (`xtask/src/dag.rs`, `ALLOWED_INTERNAL`): nothing in `crates/` depends on gpui. Add a
new crate or dependency there too.

| Crate | What it holds; where to begin |
|---|---|
| `cb-types` | Plain data, no I/O: notes, essays, dialogues, lessons, books, settings, events. `links.rs` is the policy for safe links. Enums stored in the database serialize as `snake_case`: those strings must never change |
| `cb-text` | Pure functions on text: capture grammar, search language, Markdown helpers, cite keys, quotations, premises, lesson files |
| `cb-settings` | Folders (`dirs.rs`), settings/session/secrets (`store.rs`; secrets encrypted with DPAPI), atomic file replacement (`fsx.rs`) |
| `cb-store` | SQLite: one writing thread, two reading; `repo/*.rs` per table group; `migrations/`; the capture journal; copying and importing databases |
| `cb-api` | `CoreApi` (`api.rs`): what the window may ask. `Pending<T>` (an answer to await), `StreamHandle`, `CoreError`. Feature `fake`: an in-memory core with sample data |
| `cb-core` | The real core. `start.rs` starts it; `api.rs` implements `CoreApi`; one file per topic (`essays`, `versions`, `trash`, `citing`, `backup`, `adopt`, `lessons`, …) |
| `cb-ollama` | The HTTP client for Ollama |
| `cb-ollama-host` | Finds, uses or starts Ollama; knows what is ours to stop |
| `cb-llm` | Queue for model calls in three lanes; `gate.rs` is the only code that may load or unload a model |
| `cb-prompts` | Every prompt, as Rust constants, with its JSON schema and checks |
| `cb-faithful` | Whether a rewording keeps names, numbers, negations and hedges. No model |
| `cb-enrich` | What happens to a new note (§7.1); notes that bear on a question |
| `cb-semantic` | Notes and passages near in meaning, by embeddings, in memory |
| `cb-scholar` | Search of OpenAlex, Wikipedia, SEP, IEP, Open Library (arXiv, Europe PMC optional; Wikiquote and Wikidata are written but not used): pacing, cache, `guard.rs` against harmful results |
| `cb-rank` | Which hits are about the idea, and their order |
| `cb-dialogue` | Dialogues: `engine.rs`, the passes of "Better answers" (`passes.rs`, `writing.rs`), a check for invented quotations (`check.rs`), lessons (`lesson.rs`) |
| `cb-docs` | The essay library, encodings, the recovery journal, citation styles (`cite.rs`, `cite/notes.rs`), export |
| `cb-richtext` | The editor's document: blocks, styles, undo, Markdown in and out. Text that was not edited comes back byte for byte. Plain words for other programs are made as in `Editor::selected_plain`; `Document::plain_text` is for screen readers |
| `cb-spell` | Hunspell dictionary, the philosophy list, the person's own words |
| `cb-pdf` | Pages, text in reading order, what is running text and what is not, quotations, margin numbers |
| `cb-epub` | EPUB to headings, paragraphs and quotes; "Republic, bk. VII" |
| `cb-ocr` | Words of a picture, by Windows.Media.Ocr |
| `cb-testkit` | A pretend Ollama and pretend scholarly sites for tests |
| `xtask` | `check-dag`, `check-contracts`, `contracts --write`, `dist`, `install`, `ci` |

**Threads.** gpui's main thread draws and must never wait. Every `CoreApi` call returns a `Pending` at once. The store has its own
threads; HTTP and model work run on the core's tokio runtime (3 workers). PDF and OCR work runs on threads of its own, with time
limits; never call it from the window's thread. Events come back through one subscription (`cb_ui_kit::events`).

## 6 Data and files

**Essays are Markdown files** in the folder set in Settings (`Documents\Common`, or `Documents\Common Book` where that exists).
The title is kept as typed (`documents.title`); the file name is made from it without what Windows forbids
(`cb-types/src/title.rs`), and a file renamed in Explorer takes its new name as title. The database only knows about the files
(table `documents`): versions, remarks, passages put aside, where one stopped. Deleted essays go to `<folder>\.trash`. In a file,
a gap is `[?words]`, a premise `(@label) words`, a citation `[@key]`, a footnote standard Markdown, a time in a video a link before the
paragraph's words (§7.7), and an indented line begins with three em spaces (U+2003), as Markdown drops ordinary ones.

**Notes are rows** in `entries`:

- `entry_originals`: what was typed. Only added to, guarded by triggers.
- `refinements`: rewordings, each with the result of its check (ok, flagged, rejected).
- `entries.headline` and `display_refinement` choose which is shown.
- Beside them: tags, `resources` (further reading), `entry_links`, `embeddings`, `stage_status` (what has been done to each note),
  full-text tables.

Not all of it is shown: `starred` is stored but has no button. Pinned notes float to the top of non-archived Common Book views under a quiet "Pinned" heading. Look in
`cb-types/src/entry.rs` before adding a column. To add a yes/no fact, follow `private`: `EntrySummary` and `EntryPatch` there,
`cb-store/src/repo/shared.rs` (columns are read by number: add yours last), `repo/entries.rs`, the fake's `entries.rs`, `book.rs`.

Dialogues are in `dialogues` and `dialogue_turns`; lessons in `courses`; books in `books` and `book_marks` (the files are never
copied).

**Migrations** (`crates/cb-store/migrations/`, now at **12**). An applied one is never edited: add a numbered file and register it
in `crates/cb-store/src/migrate.rs`. The database is copied to `backups\pre-migration-vN.sqlite3` first, and a newer database than
the program knows is refused. 9 and 11 make and drop the table of the removed summaries; both must stay.

| Where | What |
|---|---|
| `%APPDATA%\Common\config` | `settings.json`, `session.json` (open tabs and essay word targets), `secrets.bin`, `user.dic` |
| `%LOCALAPPDATA%\Common\data` | `commonbook.sqlite3`, `logs\common.YYYY-MM-DD.log`, `recovery\` (unsaved text), `capture\` (journal of caught thoughts), `backups\`, `cache\` (print files, words read from scans, `youtube\`: what YouTube's player stores) |

`CB_HOME=<folder>` puts all of it, and Documents, under one folder. Settings keep keys they do not know and never overwrite a
newer version's file. Backups are made daily (7 daily, 4 weekly kept; essays only if under 200 MB together) and restored at the
next start. On its first start the app copied everything from the older name, `CommonBook` (`cb-core/src/adopt.rs`); that code
stays for anyone who still has it.

## 7 How the main things work

### 7.1 A note, from thought to rewording

1. The capture box writes the words to a journal on disk, then to the store.
2. Rules (no model) see whether it is a quotation with a source. A quotation is catalogued and never reworded.
3. For a thought, the *fast* model answers once with both the cataloguing and a rewording (`cb-prompts/src/note.rs`). If it takes
   the words for a quotation, they stay as written too.
4. `cb_faithful::check` compares it with the original. If it fails, the model is asked once more for a minimal rewording
   (`rephrase.rs`, also used by ⋯ → Reword: change the rules for rewording in both files). The result is stored as ok, flagged or
   rejected. Only an ok one is shown in place of the original; the others stand in Version history as "not used".
5. Beside that, the note is embedded and linked to related notes. Without the embedding model, shared telling words are used
   instead. With it, every note is matched anew at a start if one was caught since the last time (`Core::match_notes`), so that
   old notes find new ones.
6. Then further reading is looked for, unless the note is private or the app is offline.

`cb-enrich/src/enricher.rs` runs these as stages and keeps their state in `stage_status`. What was queued, running or waiting goes
on after a restart; what *failed* does not (§11). The stages Verify, Provenance and Annotate of the design were never built and
are recorded as skipped.

**Why a note was not reworded** stands in `stage_status.state`, rows `analyze` and `refine` (look, with the person's leave, in a
copy: every folder in `backups\` has one). `waiting` says for what; `running` for long: another program holds the graphics card;
`skipped`: a quotation, or the person changed it; `degraded`: the check did not accept the rewording; `failed`: the error; no row:
the note was put back from the journal and nothing was started. The log does not tell: it says "note read and reworded" also when
that failed.

### 7.2 Further reading, and why its links are safe

Three layers, each enough to stop most trouble: the prompt forbids harmful searches; `cb_scholar::guard` drops unsafe queries and
results by rule; and `cb_types::links` allows only listed hosts (encyclopedias, libraries, publishers, DOIs), over https, with no
redirects, downloads or sign-in pages. The link is checked again just before the browser opens. Attack tests:
`crates/cb-scholar/tests/link_policy_attacks.rs`. Works that are only self-published are left out. Searches go to those sites; a
note's own text does not. (Looking up a passage of an *essay* when no model answers sends up to eight words of it as the search:
`pseudo_analysis` in `cb-enrich/src/enricher.rs`.)

### 7.3 The models

Set in `cb-types/src/settings.rs`; `cb-core/src/fit.rs` fits them to the PC and to what is installed. Never a `*-cloud` tag.
Downloads happen only when asked for.

| Role | Default | For |
|---|---|---|
| Primary | `qwen3.5:9b`, graphics card | Dialogue, the critical reader |
| Fast | `qwen3.5:4b` | All work on notes |
| Embedding | `qwen3-embedding:0.6b`, processor | Related notes, "what have I written" |
| Deep | off; `qwen3.6:35b-a3b` recommended | Only the longest of the four steps, "Take your time" |

Why these: the measurements in `docs/research/model_benchmark.md`. Its "Decision" is older: the small model now does the notes,
because it is twice as fast. Known limits of the 9b model in dialogue: it sometimes invents quotations (checked for and corrected)
and gets steps of formal proofs wrong.

### 7.4 From a book to a footnote

1. `ui/cb-ui-screens/src/reader/words.rs` takes the selected words. `cb_pdf::PageText` leaves out running heads, page numbers and
   notes, and mends words divided at line ends, by the book's own words and the spelling dictionary.
2. The place is a Stephanus or Bekker number when the margin shows one clearly, else the page, else (EPUB) the book or chapter.
3. `cb_core::citing` makes the footnote in the chosen style, in full the first time and short after.
4. The editor inserts quotation and footnote as one step, so one undo takes both back.

Pages that are only pictures are drawn at 300 dpi and read by Windows (`reader/recognised.rs`, `cb-ocr`); after that they behave
like any other.

### 7.5 Starting and closing

`app/common/src/main.rs`, in order: folders; one copy at a time (a second start hands its file to the first); the move from the
old name; panic hook; log, settings; a restore if one was asked for; the core; the window. Closing: save everything open (3
seconds at most), then `CoreApi::shutdown`, which unloads our models and stops our Ollama. If the app ends another way,
`emergency_stop` or the panic hook writes out unsaved text and stops our Ollama, and a Windows job object ends it if the process
is killed. Models in an Ollama that is not ours then stay loaded until their time is up.

### 7.6 A YouTube video

The video tab (`ui/cb-ui-screens/src/video.rs`) gives a file and a YouTube video the same orders, and typing pauses both by the same
rules (`video/auto_pause.rs`). Only the player differs:

1. The link is read in `ui/cb-ui-kit/src/workspace/youtube.rs`; the tab is `Screen::YouTube` with the video's id and name.
2. YouTube's own player runs in a small page of ours, `video/youtube/player.html`, which `webview.rs` hands to Windows'
   web view (WebView2) from memory under the address `https://common.desktop/`. YouTube wants to know who shows its player and
   refuses without an address (its error 153). No key or account is needed.
3. The page tells every quarter of a second what the player does; `video/youtube.rs` tells what the person did in YouTube's player
   (a pause there is theirs, and typing does not undo it) from what we ordered. That part knows no window and has all the tests.

What YouTube asks of whoever shows its player, and we keep to: nothing over the player or in front of it, nothing changed in it, at
least 200 × 200 points, not two at once, and not heard while its page is hidden. So it pauses when its tab is hidden or Common is
minimised, unlike a file. Nothing is downloaded. Links to YouTube's terms and Google's privacy policy, which its developer policies
ask for, are still missing (§11, "Ready to sell").

YouTube is reached as soon as such a tab is in sight, before anybody presses play, also when Common starts with one. In Offline mode,
and until it is known whether that is on, it is not.

### 7.7 Times in a video beside the text

A paragraph or bullet begun while a video is watched gets the time in the video at its first letter. In the file it is a link that
any program can follow, `[14:22](https://youtu.be/<id>?t=862 "At 14:22 in <name>") words`, or `file:///C:/...#t=862` for a file.

- **In the model it is no part of the words** (`cb-richtext/src/times.rs`: `Block::times`): it is not counted, spell checked, found
  or read out with them, the caret never meets it, and it goes where the paragraph goes. Only a link that agrees in text, title and
  address is taken for one; a paragraph always keeps words, so one whose words are deleted loses its time.
- **Where the time comes from:** `RichTextView::watched` is asked when `Editor::begins_paragraph` says so; `video::watched_now`
  answers if "Time links" is on and the video plays, waits for the typing to end, or stands in sight at a second or later.
- **Drawn** in the right margin by `essay/times.rs` over the page, with `beside_text`, as remarks are. They stand at the page's edge
  (on a very wide page as far out as beside remarks), and the margin grows for them where it is narrow. Not in focus mode.
- **A click** is `video::watch` → `Workspace::watch_from`, which opens the video if need be and emits `WorkspaceEvent::VideoAt`.
- **Notes** caught during a video keep the place in their origin (`EntryOrigin::Video`), never in their words or source. A
  copy of the app older than this lists such a note but cannot open it.
- **Export:** a time stands before its paragraph; one in a file on this PC is plain text there, because its address names folders.

### 7.8 A course, step by step

A lesson file can hold a course (`assets/lessons/how-to-write-lessons.md`, "A course with videos and texts"): a chapter then has a
part (a week), a goal, videos on YouTube, texts on the web, topics, and questions with answers. `Chapter::steps` says which of the
three steps there are (watch, read, check); a chapter without any is a chapter of a book, as before.

- **The page** (`ui/cb-ui-screens/src/lessons/steps.rs`): only the first step that is not done is open. "Done" ticks it and opens
  the next. What is done is in `app_meta` under `lessons.done.<course>`; there was no need for a migration.
- **The notes** are an essay that belongs to the chapter (`CoreApi::begin_lesson_notes`), one for each chapter: pressed again, the
  button opens the same one. It begins with the lesson's title, where it is from and a heading for each topic
  (`cb-text/src/lessons/sheet.rs`). The empty lines under the headings are only in the editor (`make_room_under_headings`), not in
  the file. Notes in which nothing was written go when they are closed (`lessons.sheet.<doc>` keeps what they began with). What
  counts as written: a word in the file, in a version or in the recovery journal, a note for next time, a passage put aside, a note
  in the margin (`essays.rs::holds_nothing`; the stand-in does the same in `Library::close`).
- **Side by side:** `Workspace::open_with_notes`. Where there is room for one page only, the notes wait behind the video or text.
- **A text** is `web_page.rs` (`Screen::Web`), in the web view of `webview.rs` that YouTube's player uses too, with a folder of its
  own (`cache\web`). Links lead on within the site; others open in the browser, also those that are only led to another site by the
  server; nothing is downloaded; only `https://`. In Offline mode it asks first. A PDF can be opened at a page with `#page=12` at the
  end of its address. Whoever comes to the page with the keyboard (F6, Ctrl+Tab) has it in the text at once, and F6 or Tab at its
  end leads out again. Common's shortcuts work from inside it (`webview::shortcut`): a new one of the whole window has to be
  known there, and a test says so.
- **Several videos** of a lesson follow one another in the same tab: "Video 2 of 4" and "Next: …" under the player. Each is another
  page of the web view with a number of its own (`attempt`), and what the page before still reports is dropped by that number.
- **An update of the lessons** finds a chapter by its id, or else by its title, and what is done in it goes with it.
- **The two courses** are files in `assets/lessons/`, listed in `cb_text::lessons::INCLUDED`. The readings of *Mechanics* are pages of
  MIT's own course book (one PDF of 80 MB). If MIT ever puts another edition there, the page numbers have to be looked up again: some
  chapters have no text in the PDF, only pictures of it, and the book's own list of contents is off by a page in places.
- **The book is fetched once.** The web view keeps no file that is larger than an eighth of its cache, so the cache for reading may
  have 800 MB (`LARGEST_KEPT` in `webview.rs`): the first reading loads 80 MB, the next ones 0.1 MB. It fills only with what is read.
  MIT gives no answers to its problem sets: the results in the "Practice" lessons were worked out for Common.

## 8 The window

Screens are in `ui/cb-ui-screens/src/`: `essay.rs` and `essay/`, `book.rs` (Common Book), `dialogue.rs`, `lessons/`, `reader.rs`
(books), `capture.rs`, `anywhere.rs` (the box over other programs), `settings.rs`, `history.rs`, `trash.rs`, `insert.rs`,
`welcome.rs`, `video.rs` (lectures, from files and YouTube), `web_page.rs` (the texts of a lesson). The frame around them (sidebar, tabs, two sides, status line) is `ui/cb-ui-kit/src/workspace.rs` and its folder; the
command palette is `palette.rs` beside it. The kit never depends on the screens; they register a `ScreenFactory`.

- Colours are tokens with a dark and a light value (`theme.rs`), lengths go through `px()` so text size scales, icons must be
  listed (`ExtraIcons`, `ScreenIcons`), and everything that scrolls uses `cb_ui_kit::scrolls` or `around`.
- Everything clickable goes through `shell::pressable`, which gives it a name and role for screen readers.
- The main commands of the app and of the page in front are in the command palette (Ctrl+P); a new one belongs there too. For a
  page, follow `ExportToWord`: its name in `actions!` (`lib.rs`), a line in the page's `palette_commands`, `.on_action` in its
  `render`, a line in its ⋯ menu; then `cargo xtask contracts --write`, which lists these names. For one that needs no page:
  `add_command`.

| Keys | Do |
|---|---|
| Ctrl+P / Ctrl+Shift+P | Search everything / commands only |
| Ctrl+N, Ctrl+E, Ctrl+Alt+O, Ctrl+Alt+V, Ctrl+Alt+Y, Ctrl+, | New essay, Common Book, open a book, a video file, a YouTube video, Settings |
| Alt+Space, Alt+Left/Right, Ctrl+Alt+T | While a video is open, from any page: play or pause, skip, put the time in the essay |
| Ctrl+J; Ctrl+Alt+J anywhere | Catch a thought |
| Ctrl+; or Ctrl+Shift+I | Insert from Common Book |
| Ctrl+Alt+0…3, Ctrl+Shift+7/8/9, Ctrl+Shift+. | Paragraph styles, lists, quote |
| Tab, Shift+Tab | Indent the line, or each selected paragraph, and back; in a list one level in or out. The way out of the text with the keyboard is F6 |
| Ctrl+Alt+F, Ctrl+Shift+6 | Footnote, numbered premise |
| Ctrl+Shift+G, Ctrl+G | Mark a gap, next gap (in a book: go to page) |
| Ctrl+Shift+F, Ctrl+Shift+X | Follow a word, put a passage aside |
| Ctrl+Shift+D | Dim other paragraphs (essay focus) |
| Ctrl+Alt+R in Common Book | Pair two unrelated notes |
| Ctrl+Alt+M, Ctrl+Alt+W, Ctrl+Alt+L | Remark in the margin, what have I written, leave a note for next time |
| Ctrl+F, Ctrl+H, F3 | Find, replace, next |
| Ctrl+Alt+Left/Right, F6 | Move the page to a side, switch sides (with one page: on to the next control) |
| Ctrl+Enter in a book | Quote the selected words in the essay |
| F11, F2, Ctrl+Shift+E | Focus mode, rename, export to Word |

**Looking at a screen without opening a window:** the `prototype` example reads `CB_SCREEN` (`essay`, `book`, `dialogue`,
`settings`, `welcome`, `capture`, `trash`, `lessons`, `reading` for the book in `CB_PDF`, `video` for `CB_VIDEO`, `youtube` for `CB_YOUTUBE`, `capture-window`; `lessons` with `CB_COURSE=mechanics-mit-801sc/l4` for a lesson of a course; `+` after it shows it
in use), `CB_LOOK=light`, `CB_TEXT=1.3`, `CB_SIZE=1440x900`, `CB_BAR` (situations, such as `menu` for a note's menu: search
`CB_BAR=` in `examples/prototype.rs`), `CB_PDF`, `CB_OPEN`, `CB_DO="press ctrl-h; type x; click X Y"`, and with `CB_SHOT=file.png`
writes a picture and ends. The app itself takes the first five of `CB_SCREEN`, and `CB_LOG=debug`.

## 9 Tests

2,527 tests, all passing (2026-12-22), and 33 ignored; a full run needs no network, model or window.

- The core is tested on a pretend Ollama and pretend web sites (`cb-testkit`, `testdata/scholar`); the window on `FakeCore`,
  headless, driven by keys and clicks (`ui/cb-ui-screens/tests/common/mod.rs`).
- What both cores must do is in `cb_api::conformance`, but only its cases about folders and lessons run on the real core. For
  anything else write a test in `crates/cb-core/tests` too.
- `cb-prompts` and `cb-ollama` compare with stored files: after a wanted change, raise the prompt's `VERSION` and run with
  `CB_BLESS_GOLDEN=1` / `CB_UPDATE_GOLDEN=1`.
- `the_deeper_model_is_opened_for_the_replies_that_want_it` fails when the PC is short of memory: it asks how much is really free.

Some test nothing by default. Those in the first three rows pass without doing anything until the variable is set; the others are
`#[ignore]` and need `-- --ignored` (the known faults then fail):

| Need | Tests |
|---|---|
| `CB_LIVE_OLLAMA=1` | A real Ollama: `cb-ollama`, `cb-llm`, `cb-testkit` |
| `CB_IT_OLLAMA_SPAWN=1` | Starting a real Ollama: `cb-ollama-host/tests/spawn_live.rs` |
| `CB_LIVE_NET=1` or `CB_IT_NET=1` | The real scholarly sites: `cb-scholar` |
| `CB_REAL_EPUB`, `CB_REAL_SCAN`, `CB_REAL_OUT`, `CB_REAL_PAGES` | Real books: run `tools\scripts\trials.ps1`. The books (Plato's *Dialogues*, Standard Ebooks; Taylor's *Aristotle on his Predecessors*, 1907, Internet Archive) are in `testdata\real-books`, not in git |
| `CB_REAL_VIDEO=<folder>` | Real videos through Windows' own player: `cb-ui-screens/tests/real_video.rs` (run after any change of `video/player.rs`; a name with a letter such as ä belongs in the folder) |
| the internet | YouTube's real player: `python tools\scripts\youtube_trial.py` plays a video in the trial window, out of sight, and takes pictures (run after any change in `video/youtube/` or `webview.rs`). With `--course mechanics-mit-801sc/l4` it begins at that lesson, also for its texts |
| nothing | Known faults waiting to be fixed: `cb-llm/tests/review_*.rs`, `cb-prompts/tests/review_adversarial.rs`; timing tests for release builds |

To see what the real model says: the examples `compare` and `lesson_talks` in `crates/cb-core/examples/` (how to run them is at
the top of each). Both are for dialogues. For the prompts on notes there is nothing yet: write a small example like `compare` with
`auto_enrich` on, run it before and after the change on the same hard notes, with both `qwen3.5:4b` and `qwen3.5:9b` (which does
the notes while a dialogue has it loaded), and read the answers. `smoke` only checks that the core starts and finds Ollama.

**Do not use `cargo xtask ci` as a check**: its first step is `cargo fmt --check`, which cannot pass on code laid out by hand, and
it stops there. Never "repair" it with `cargo fmt`. Run the tests, `cargo xtask check-dag` and `cargo xtask check-contracts`
instead.

## 10 Conventions

- **Comments and interface text are plain everyday English**: what a thing is for and why, no jargon. Match the style around you.
- **Do not run `rustfmt`** over existing files: the code is laid out by hand and wide, and a reformat would bury every change.
- The build has no warnings; keep it so. `unsafe` is denied except in the few modules that call Windows. `unwrap` only in tests.
- Leave pinned versions (`=`) as they are, also where `Cargo.toml` gives no reason (`gpui-kit`, `gpui_platform`, `icu_segmenter`).
  Use `--locked`.
- New features get a test on the fake core, and the fake must behave like the real one.
- A new idea, once decided, goes in `docs/TODO.md`; what was done, in `docs/RESUME.md` with its date.
- Commit messages say what changed for the person, then how.

## 11 What is left

Open in `docs/TODO.md`:

- Say when a note waits because another program holds the graphics card.
- An hour with a real screen reader (Narrator, NVDA). Real dragging with a mouse, OneDrive folders and catching selected text from
  every browser were not tried by hand either, nor the downloads of models, nor a Word file with footnotes opened in Word. Never
  judged on the real model: how good the notes in one request are (§7.1), the critical reader, and "Keep what you worked out".
- EPUB lacks the floating bar under a selection (selection bar buttons and right-click commands now include "Keep in Common Book" and "Discuss").
- **Ready to sell** (left alone until asked): check the name ("Common App" is a registered trademark, for college essays);
  installer, signature, updates; setting up Ollama and the models for the buyer; OpenAlex without a key; a proper review of
  renaming, saving, deletion, backup and the move of data (built after the tag `full-rigor-checkpoint`, with fewer reviews);
  licences and crash reports; links to YouTube's terms and Google's privacy policy, and terms and a privacy policy of our own; price.

Before any release: `CB_PROJECT_URL` in `.cargo/config.toml` is a placeholder and must become a real page; `zip 8.6.0` (through
`docx-rs`, and in `cb-epub`, which reads files from outside) has known advisories: none is reached as it is used (entries are read
one by one, never `extract`; no encryption, no old formats), so keep it so; the licence audit in `docs/research/deps-audit` was
made before the window and book crates were added.

Known small faults:

- A tooltip of the page beside a YouTube video can be cut off at the edge of YouTube's player (§12).
- **A note whose rewording failed** (the model stopped, say) is not tried again, nothing on the page says so, and ⋯ → Reword is
  not offered for it. A thought put back from the journal after a crash is not reworded either.
- A scan of pictures only gets its list of words when it is opened the second time; until then words divided at a line's end are
  mended from nearby pages and the dictionary.
- A line of only a year at the foot of a page is taken for its number; a one-line note under double-spaced text is not recognised;
  translators that a catalogue lists with no role stay as authors.
- The journal of caught thoughts is never shortened. "Yesterday" means 24 to 48 hours ago, and dates of older notes are those of
  UTC. A search hit on a note opens Common Book without picking the note.
- `CoreApi::retry` answers "Not available in this prototype"; comments marked `TODO(prototype)` in the core say what is missing
  where.

## 12 Traps

- **Disk.** One full build with tests and release takes about 100 GB in `target`. Several copies building side by side once filled
  the disk (471 GB). Run `cargo clean` when a round of work is done; nothing in `target` is worth keeping.
- **Memory.** "memory allocation failed", "only metadata stub found", "invalid metadata files" or os error 1455 while there is
  free RAM mean Windows is out of *committed* memory. Look at `Get-Counter '\Memory\Committed Bytes','\Memory\Commit Limit'`. On
  this PC the usual cause is the ASUS lighting service (`LightingService`), which leaks a handle for each program started;
  restarting it needs an administrator and the person's yes, each time. Build with `-j 5`.
- **Two working copies must not share one `target`** while they have the same package version: their crates get mixed up.
- **Text that looks unused may not be:** `app/common/build.rs` embeds `docs/design/brand/app.ico`; a spelling test reads
  `docs/DESIGN.md`; code comments cite `docs/design/*` and `docs/research/*`.
- **PDF export starts Edge.** It must be started without `__COMPAT_LAYER`, or it starts itself again.
- **YouTube's player, and a web page, is a window of its own** inside ours and lies over everything gpui draws. Whatever we draw over it (a menu, a
  dialog, something dragged) is seen only while it is hidden: `webview::is_covered`. A new kind of overlay belongs there.
- **Never call the web view from inside gpui**, also not by dropping it: such a call lets Windows deliver messages, and gpui panics
  when one reaches it at work. Its calls are made in the page's own loop (`VideoScreen::youtube`, `WebScreen::new`), its reports only written down.
- A PC that is already running Ollama is common: it is then used and left alone, also on closing.

## 13 Other documents

| Read | For |
|---|---|
| `docs/TODO.md` | Every feature decided on, done or open, and what was turned down |
| `docs/RESUME.md` | The dated log, newest first, with where each feature's code is |
| `docs/design/richtext-editor.md`, `side-by-side.md`, `studio-ui.md`, `studio-tokens.json` | The editor, two pages, the look. Later decisions for a calmer look win over `studio-ui.md` |
| `docs/DESIGN.md` | The first design (long). §0 and §4 to §8 explain why things are as they are; the note at its top says what is history |
| `docs/plans/SETTLED.md`, `verdict.md` and the plans beside them | Why answer depth, folders and lessons are as they are |
| `docs/contracts.md` | A generated list of the crates' public API. After changing one: `cargo xtask contracts --write` |
| `docs/research/` | The model benchmark, fonts, the shapes of the scholarly sites' answers, licences |
| `docs/mockups/project/Studio-*.dc.html` | The approved pictures of the look |
| `assets/lessons/how-to-write-lessons.md` | The format of a lesson file |
