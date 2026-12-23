# Common: what was done, and when

A dated log, newest first. **What the project is, how it is built and what to watch for is in [`PROJECT.md`](PROJECT.md): read
that first.** Where a paragraph says "uncommitted", that was true when it was written; everything here is in git now (the work up to
the scroll bars as `57ea690`, ideas 20 to 36 as `3d0ff8e`, ideas 37 to 45 merged as `516cf9c`).

**What to build next: [`TODO.md`](TODO.md)** (2026-12-18).

**Courses, step by step, and two on physics (2026-12-22, evening):** asked for as lessons that "involve multimedia", with a button that
opens a course's video or text beside "a pre-populated note taking sheet", for somebody who begins with a little physics from
school. Pictures were shown; chosen was "B: step by step". Then: "For the MIT textbook, I would like to use the readings they provide."
- **For the person:** a lesson of a course has up to three steps, Watch, Read and Check yourself, and only the first that is not done
  is open. "Watch with notes" and "Read with notes" open the video, the web page or the PDF inside Common, beside a page for notes
  with the lesson's title, where it is from and a heading for each topic. Pressed again, the same notes come back. Notes without a
  word in them go by themselves. "Next: …" under the player goes on to the lesson's next video. Answers are hidden until asked for.
- **Getting ready for physics** (12 lessons) needs a little physics from school. **Mechanics** follows MIT 8.01SC (51 lessons in 12
  weeks): MIT's videos, 44 readings in MIT's course book, each opened at its page, and MIT's 12 problem sets. 155 questions in all.
  Everything of others is only linked. The words, the questions and the answers are Common's own.
- **MIT gives no answers** to its problem sets: the results in the "Practice" lessons were worked out for Common. Three readers
  went over all questions; every result was right, 15 hints or sentences were mended.
- **Anybody can write such a course:** "How to write lessons" has the form of it.
- **Checked:** with the real pages, by script and out of sight: MIT's book at its page (all 44 pages were compared with the book), an
  OpenStax page, the videos one after the other, typing beside them, links that lead elsewhere, a page that does not come and the way
  back, the keyboard into a page and out again. Three readers and three who doubted them found 22 faults before any test ran; two
  more, who read only the mends, found nine small ones. All are mended.
- **Not tried by hand:** a real mouse and keyboard, two texts side by side, a slow connection (the first reading loads 80 MB),
  another keyboard than a US one.
  Not each of the 221 videos was played; YouTube says that all of them are there and may be shown elsewhere, and all 25 addresses
  of texts answer.
- **All 2,527 tests pass** (33 ignored): 22 more than before.
- **Installed** the same evening; the 51 files of notes, settings and essays were the same before and after. The program from before
  is `dist\previous\Common-before-lessons.exe`.
- **Where it is:** `PROJECT.md` §7.8. No new library, no migration.

**The time in the video beside what is written, and Tab (2026-12-22):** asked for so that one can go back and "watch what inspired the
question". Three pictures were shown; chosen was "B: in the margin", on the page's own margin at the right, not next to the text.
- **For the person:** each paragraph or bullet begun while a video is watched gets the video's time in the right margin. A click plays
  the video from there, and opens it again if it was closed. A right click takes the time away. "Time links: On/Off" is beside
  "Auto-pause", in the palette and in Settings → Video; turning it off leaves the times that are there. Editing what is written adds
  none. A note caught with Ctrl+J during a video keeps its place in it too. For YouTube and for files.
- **Tab indents** the first line of a paragraph, or of each selected one; Shift+Tab takes it back; in a list both change the level as
  before. So Tab no longer leaves the text: F6 does.
- **Privacy:** a time in a file on this PC names its folders in the essay's file. It is plain text in exports, and never goes to the
  model or to an online search.
- **Checked:** with YouTube's real player and with a real file, by script and out of sight: typing, the new time, a click on it with
  the video open and closed. Four readers and four who doubted them found 18 things, and
  three more readers found 6 in what was mended; all are mended, each with a test where one is possible.
- **Not tried by hand:** a real mouse and keyboard, an East Asian keyboard, a lecture of an hour and more, Word with the exported file.
- **All 2,505 tests pass** (33 ignored): 49 more than before.
- **Installed** on 2026-12-22; the program before it is `dist\previous\Common-before-times.exe` (not in git). The release was first tried
  on a hidden desktop. Notes, settings and essays were compared before and after: the same.
- **Where it is:** `PROJECT.md` §7.7; `cb-richtext/src/times.rs`, `edit/times.rs`, `edit/indent.rs`, `essay/times.rs`.

**YouTube videos in the video tab (2026-12-21, late evening):** asked for as "YouTube or other online videos that pause when typing",
then "Just YouTube for now". Two pictures were shown; chosen was YouTube's plain player with Common's own bar under it.
- **For the person:** `Ctrl+Alt+Y` or "Open a YouTube video…" in the palette asks for the link (one that was just copied is there
  already) and opens the video beside the essay. Pausing while typing, the short rewind, timestamps, marks, notes, speed and the
  shortcuts are those of a file. The tab keeps the video's name and place for the next start.
- **Different from a file:** it needs the internet; YouTube sees what is watched and may show advertisements; it pauses when its page
  is hidden; the player is away while a menu or dialog lies over it; one plays at a time. A video whose owner forbids it elsewhere
  says so and offers "Open on YouTube". In Offline mode the tab asks first ("Watch it anyway").
- **Checked:** with the real player, out of sight, by script: playing, typing, going on, clicks in the player, links with a place,
  the end, menus and dialogs over it, a missing video, a small and a minimised window. Four readers and four who doubted them found 14
  small things, all mended; the tests for four of them were seen to fail with the fault put back. `SmartScreen` is off in the web view,
  which would tell Microsoft what is opened.
- **Not tried by hand:** a click with a real mouse in the player followed by typing, sound, advertisements, live streams, two screens.
- **All 2,456 tests pass** (33 ignored): 39 more than before.
- **Installed** the same evening; the program before it is `dist\previous\Common-before-youtube.exe` (not in git). The release was
  first tried on a hidden desktop with a YouTube tab left open: it came back with its name and place, and closed cleanly. Notes,
  settings and essays were compared before and after: the same.
- **Where it is:** `PROJECT.md` §7.6. New libraries: `webview2-com` 0.39.1 and `raw-window-handle` (`Cargo.lock` was extended by hand,
  nothing else in it changed). Tests: `ui/cb-ui-screens/tests/youtube.rs`, `src/video/youtube/tests.rs`; with the real player
  `tools/scripts/youtube_trial.py`.

**The new features tested and mended, the name back to Common, installed (2026-12-21, evening):** the two entries below were written
without a compiler. This is what building, testing, reading and trying them on this PC came to.
- **The name is Common again** everywhere (`brand.rs`, `build.rs`, `Cargo.toml`, `xtask`, the lessons, the documents). No folder named
  Octavo was ever made on this PC, so nothing had to be moved back.
- **Opening any video crashed the app**, and so did skipping, the timeline, the marks and playing on after a pause: pages touched the
  workspace while it was being changed. Also mended: the place where a video was left was forgotten; Alt+Space no longer opened the
  window's own menu; two quick skips counted as one; a video with a letter such as ä in its name or folder did not open; each
  picture was made twice; the screen went dark during a lecture; a message on the black page could not be read in the light look.
- **How it behaves now:** hiding a video's tab does not stop its sound, and the shortcuts and typing still reach it. Closing the app
  pauses it before anything is saved. Without a video open, Alt+Space, Alt+Left/Right and Ctrl+Alt+T do nothing of the video's.
- **Notes:** "Pair two" draws from all notes, not the newest 250, and stays when notes are read again; the list no longer jumps along
  with a note that is pinned or unpinned; a target length is found again when the app reopens its tabs; the EPUB bar fits a narrow page.
- **Lessons:** 46 mistakes of fact or wording mended in the three new ones (*East of Eden* 22, *The Three-Body Problem* 13, Hegel 11).
  Read against summaries and memory, not against the books: the wording of Miller's translation above all is unconfirmed.
- **Real videos** were played through Windows' own player by `ui/cb-ui-screens/tests/real_video.rs` (`CB_REAL_VIDEO`, `PROJECT.md` §9).
- **All 2,417 tests pass** (33 ignored): 50 more than before the two entries below.
- **Installed** for the first time as a commercial app would be: release build, `%LOCALAPPDATA%\Programs\Common Desktop\Common.exe`,
  Start Menu entry "Common" (`cargo xtask install`, run in the person's own terminal). It opened a library made by the older build on
  a hidden desktop first. Notes, settings and essays stayed where they were: `%LOCALAPPDATA%\Common`, `%APPDATA%\Common` and
  `Documents\Common Book` (in OneDrive), compared file by file before and after.
- **Not tried by hand:** dragging a video from Explorer, sound, videos of a phone held sideways, long lectures.

**Three new bundled lessons + Video Lecture tab with typing auto-pause (2026-12-21):**
- **Bundled lessons:** added `assets/lessons/hegel-phenomenology.md` (Hegel, *The Phenomenology of Spirit*, 9 chapters), `assets/lessons/steinbeck-east-of-eden.md` (Steinbeck, *East of Eden*, 8 chapters, copyright-safe without verbatim quotations), and `assets/lessons/cixin-three-body-problem.md` (Liu Cixin, *The Three-Body Problem*, 8 chapters, copyright-safe without verbatim quotations), registered in `crates/cb-text/src/lessons/mod.rs`.
- **Video Lecture tab (`Screen::Video`):** native Windows WinRT `MediaPlayer` Frame Server + D3D11 BGRA readback player (`ui/cb-ui-screens/src/video/player.rs`) with GPUI `RenderImage` display (`ui/cb-ui-screens/src/video.rs`); open via `Ctrl+Alt+V`, Command Palette ("Open a video…"), drag-and-drop (`mp4`/`m4v`/`mov`/`mkv`/`webm`/`avi`/`wmv`/`ogv`), or CLI file open; opens side-by-side beside essays and persists playback position in `session.json` (`TabState::VIDEO`).
- **Auto-pause while typing & customizable Video settings:** deterministic `AutoPauseMachine` (`ui/cb-ui-screens/src/video/auto_pause.rs`) paired with workspace keystroke observation (`Workspace::observe_typing` / `is_typing_keystroke` in `ui/cb-ui-kit/src/workspace.rs`). Defaults tuned for lecture note-taking (immediate pause on first keystroke in the notes pane or Quick Capture, 2.5 s resume delay, 2 s rewind on resume, never auto-resuming a manual pause, skipping navigation/shortcut keys). Fully customizable under **Settings → Video** (`VideoSettings` in `crates/cb-types/src/settings.rs`, validated in `crates/cb-settings/src/validate.rs`, UI in `ui/cb-ui-screens/src/video/settings_view.rs`).
- **Lecture note-taking ergonomics:** global controls from the essay pane (`Alt+Space` play/pause, `Alt+Left`/`Alt+Right` skip, `Ctrl+Alt+T` insert `[m:ss]` timestamp into the open essay + timeline bookmark tick), "Take notes beside" button, timestamped Quick Capture note button, playback speed menu, volume/mute control, and integration tests in `ui/cb-ui-screens/tests/video.rs`.
- **Verification note:** edited in a Linux container without a Rust/Windows MSVC toolchain; run `python tools\scripts\all_tests.py` and `cargo xtask contracts --write` on Windows to compile, run all tests, and refresh `docs/contracts.md`.

**Rebranded to Octavo (undone the same day, see above) + five focused creativity features (2026-12-21):**
- **Rebrand (`Octavo`), undone:** updated `crates/cb-types/src/brand.rs`, `versions.rs`, `app/common/build.rs` & `Cargo.toml`, `cb-settings/src/dirs.rs` (migrating cleanly from `Common` and `CommonBook`), `cb-llm/src/gate.rs`, `cb-text/src/lessons/`, `ui/cb-ui-screens`, and `xtask` (`Octavo.exe`, `dist/Octavo`, `Octavo.lnk`). *Common Book* remains the notes section inside the app.
- **Paragraph focus dimming:** `EditorSettings::dim_other_paragraphs`, `Palette::dimmed` & `BlockLayout::dimmed` in `ui/cb-ui-richtext/src/{layout,lib,element}.rs`, `ToggleDimParagraphs` (`Ctrl+Shift+D`) in `essay.rs`, essay `⋯` menu, Command Palette, and Settings -> Essays (`essay_look.rs`).
- **Two unrelated notes pairing:** deterministic pairing engine with tests in `crates/cb-text/src/pair.rs`; full-page calm `PairView` in `ui/cb-ui-screens/src/book/pair.rs`, wired via `PairNotes` (`Ctrl+Alt+R`), Command Palette, and a quiet "Pair two" button in Common Book.
- **Quiet essay word target:** `SessionState::doc_targets` in `crates/cb-types/src/settings.rs` and `ui/cb-ui-kit/src/workspace/session.rs`; `SetTargetLength` action, inline bar, `parse_target_words` / `words_label`, essay `⋯` menu, and Command Palette in `ui/cb-ui-screens/src/essay.rs` & `essay/saving.rs`.
- **Working pinned notes:** `EntryQuery::pinned_first` in `cb-types`, SQLite `cb-store/src/repo/entry_query.rs`, `FakeCore` `cb-api/src/fake/entries.rs`, and quiet "Pinned" grouping + live reload in `ui/cb-ui-screens/src/book.rs` & `book/list.rs`.
- **EPUB Keep & Discuss parity:** `KeepInBook` and `DiscussWords` in `ui/cb-ui-screens/src/reader.rs` & `reader/epub.rs`.
- **Verification note:** edited in a Linux container without a Rust/Windows MSVC toolchain; run `python tools\scripts\all_tests.py` and `cargo xtask contracts --write` on Windows to compile, test, and refresh `docs/contracts.md`.

**Clean-up (2026-12-21):** [`PROJECT.md`](PROJECT.md) was written for whoever goes on with this. The folder `target\paused` that
older entries name is gone: the app from before ideas 37 to 45 is `dist\previous\Common-before-37.exe`, the two books for the
trials are in `testdata\real-books` (not in git), and the scripts worth keeping are in `tools\scripts`. Plans and samples that
no longer said anything true, and code nothing used (about 10,000 lines with its tests, `tools/cb-eval` among it), were removed; git has them
(`516cf9c` is the last commit with all of it). `docs/contracts.md` was written again from the code. All 2,367 tests pass (31
ignored); there are fewer than before because the tests of removed code went with it. Readers of the change found one thing it
had altered, now put right: old notes were matched with newer ones at a start only because rewordings were counted as unread;
`Core::match_notes` now asks whether a note was caught since (`cb-core/tests/related.rs`). That test found an older fault: a request for embeddings made
before the models were chosen at a start waited until the next one came (`Scheduler::models_chosen` woke only the other queue). `dist\Common.exe` is still the build
from before the clean-up. Not removed, but faults of the app they came upon, are in `PROJECT.md` §11.

**Ideas 37 to 45 (2026-12-20): done and installed** in `dist\Common.exe` (21:00); the one before is
`dist\previous\Common-before-37.exe`. Chosen: 37 where I stopped, 38 the same essay on both sides, 41 from the quotation back to
the book, 42 Stephanus and Bekker numbers, 43 scanned books (Windows' own text recognition), 44 EPUB beside the essay, 45
dropped files and books in the bibliography (`TODO.md`, "Proposed later on 2026-12-20"). Built on branch `ideas-37-45` and merged into
`master` the same night, at the person's word. Database step 12 (`where_stopped`) is new.
- Four builders; two reviews (6 essay-side, 18 book-side faults); a trial on two real books, Plato's complete Dialogues
  (Standard Ebooks EPUB) and Taylor's 1907 Metaphysics I (Internet Archive scan), kept in `testdata\real-books`. Every fix
  was checked by a reader of its own, and the faults those found were fixed too: EPUB Find's starting place, EPUB footnotes
  naming the work (groups of works, the contents' own nesting, one-work books), and seven in quotations from scans (text told
  from notes by line spacing, running heads, columns, drop caps, short marks found back, covers, co-authors). Words divided at
  a line's end without a hyphen are mended with the essays' dictionary too ("intelli / gent" over a page break).
- All 2,482 tests passed at 20:35 (35 ignored); the four crates changed after it, 484 tests, at 20:50. The real-book trials
  are `#[ignore]` tests that take the book's path from an environment variable; `tools\scripts\trials.ps1` runs them all. They pass, and the footnotes read "Republic, bk. VII", "Laws, bk. VII".
- Memory with the Dialogues open (debug): private 45 MB before, 97 MB after opening, 87 MB at the end; the book's parsed text
  alone is about 32 MB of it. Not measured again in release.
- Left, none of it found to do harm: the book's word list is gathered once when a book opens, so a picture-only scan's is
  empty until reopened (the dictionary and the pages near make up for it); a lone line of figures at a page's foot ("1907.")
  is still taken for its page number; a single-line note below double-spaced text is not found; a smaller line at the left
  edge below the notes is taken for the notes; translators listed with no role in a catalogue record stay as co-authors.
- **Disk and memory:** the build folder `target\p1` reached 471 GB on 2026-12-20 when many copies built side by side; at most
  two copies at once, and delete it (`rd /s /q target\p1`) after each round. Builds that fail with "memory allocation failed"
  and odd rlib errors while RAM is free: Windows is out of committed memory; the ASUS AURA SYNC lighting service
  (`LightingService`) leaks a handle for every program started; restarting it (as administrator) freed 90 GB.

**Renamed (2026-12-18):** the product is **Common**; "Common Book" is now only the notes section inside it. The name lives
in `crates/cb-types/src/brand.rs` (that file says what else to change next time). On the first start the app copies notes,
settings and keys from the `CommonBook` AppData folders (`cb_core::adopt_previous`, `cb_store::copy_database`); the old
folders are only read, and the move does not finish if the old app was used meanwhile. Essays stay in `Documents\Common Book` where that folder exists; new installs use
`Documents\Common`. `CB_HOME=<folder>` runs the app on a copy of someone's data. The program to
open is `dist\Common.exe`.
The repository folder keeps its name, and
older documents below still say "Common Book" for the product.

**Ideas 20 to 36 (2026-12-20): done** (`TODO.md`, "Proposed on 2026-12-20"; 28 to 34 were turned down). Built in four groups,
each installed in `dist\Common.exe` when it was done, and committed as `3d0ff8e`. Group 1 (20 gaps, 23 numbered premises, 24
following a word) went in first; the one before it is `target\paused\Common-before-premises.exe`. Where things are: `cb-richtext/src/{gaps,premises}.rs` and
`edit/{gaps,premises,follow}.rs`, `cb-ui-richtext/src/{gaps,follow,notes}.rs`; in a file a premise is `(@label) words` and a gap
`[?words]`. All tests pass; `the_deeper_model_is_opened_for_the_replies_that_want_it` fails when the PC is short of memory while
it runs, because it asks how much really is free.

Group 2 (21 remarks in the margin, 26 the argument in steps, 27 objections that stay until answered) went in at 14:20; the one
before it is `target\paused\Common-before-remarks.exe`.
Where things are: table `beside` (migration 7), `cb-types/src/beside.rs`, `cb-store/src/repo/beside.rs`,
`cb-richtext/src/edit/meant.rs`, `cb-ui-richtext/src/beside.rs`, `cb-ui-screens/src/essay/{jot,stands,argument,margin}.rs`,
tests `cb-ui-screens/tests/beside.rs`.

Groups 3 (22 what I have written, 35 questions that gather notes) and 4 (36 a PDF beside the essay) went in next; the one before
is `target\paused\Common-before-pdf.exe`. They are migrations 8
(`gathered`) and 10 (`books`, `book_marks`). Idea 25 (a line for what each paragraph says) was built, tried on the real models,
found unreliable and taken out on the user's word: migration 9 made its table and 11 removes it with the writer's own lines.
The program without it is the one in `dist\Common.exe` (all 2,336 tests pass); the one that still had the summaries is
`target\paused\Common-with-summaries.exe`.
Where things are: `cb-text/src/written.rs`, `cb-core/src/{written,gather}.rs`, prompt `cb-prompts/src/bears.rs`,
`cb-ui-screens/src/essay/written.rs`, `book/bears.rs`, the PDF crate `crates/cb-pdf` (hayro 0.10; `made.rs` writes the
small books the tests open) and its screen `cb-ui-screens/src/reader.rs` with `reader/`. How the work went, branch by
branch, is in `target\paused\ideas-20-36.bundle` (`git fetch target/paused/ideas-20-36.bundle group36`). Working copies that share
`target\p1` must each have their own workspace version (in `Cargo.toml` and for the members in `Cargo.lock`, set back to 0.1.0
before a commit), or cargo takes one copy's crates for another's.

**Ideas 1 to 17 (2026-12-19): done** (`TODO.md`, "Proposed on 2026-12-19"). Built, merged, reviewed, in this folder (uncommitted)
and in `dist\Common.exe`. The review found 23 real faults; all are fixed now. Not tried by hand: taking the selected text from
Edge, Chrome, Firefox, Acrobat and Word (`app/common/src/selection.rs`), the new prompts with the real model (critical reader,
"Keep what you worked out"), footnotes opened in Word.

**Progress and depth, and the six open findings (2026-12-19, evening): done.** In this folder (uncommitted) and in
`dist\Common.exe`. All of `plans/review-left.md` is fixed. "Better answers" became four steps (`cb_types::Depth`: Right away,
Think first, Think twice, Take your time). Where things are: the passes of a reply are `cb-dialogue/src/{passes,writing,check,
progress,times}.rs`, their prompts `cb-prompts/src/dialogue/passes.rs`, the line on the page `cb-ui-kit/src/working.rs`
(`WorkingLine`), the menu `cb-ui-screens/src/dialogue/depth.rs`, unsent drafts `cb-ui-kit/src/unsent.rs` (kept in
`session.json`). Anything new that a person types on a dialogue page belongs in `DialogueScreen::unsent()`.
Never tried with the real model: the times, the limits on thinking, how good the four steps are. To judge them, with Ollama
running: `cargo run --release -p cb-core --example compare -- questions.txt answers.md`.

**Essay folders (2026-12-19, night): done.** In this folder (uncommitted) and in `dist\Common.exe`. Where things are: the list and
what follows essays moved in Explorer is `cb-core/src/shelf.rs`, files and folders `cb-docs/src/{library,folders}.rs`, the
rows `cb-store/src/repo/shelf.rs`; the sidebar `cb-ui-kit/src/workspace/{tree,moving}.rs`, "Move to..." `cb-ui-kit/src/move_to.rs`,
the folder before the title `cb-ui-screens/src/essay/place.rs`. Code that moves files calls `essays::moved`, never `record`.
Tests: 1,938 below the window and 190 of the windows pass. Not tried: OneDrive, a network drive, a folder another program
has open, "Show in Explorer" by hand.

**Two pages side by side (2026-12-20): done.** In this folder (uncommitted) and in `dist\Common.exe`; the branch `side_by_side` in
`target\paused\unfinished-3.bundle`. A tab is dragged to the left or right half of the page; two sides at most. The design and
every decision: `docs/design/side-by-side.md`. Where things are: `cb-ui-kit/src/workspace/{sides,dragging}.rs`, what is kept for the
next start `cb-types/src/settings.rs` (`SessionState::keep_tabs`), pages at half width in each screen (`page_width`), plain words that
are selected together with the text around them `cb-ui-screens/src/plain.rs`. All tests pass (2,231, and two more for `plain.rs`); the
real program opened sessions with one and with two sides on a hidden desktop. Not tried: dragging with a real mouse in the
real program, a screen reader, Windows snap layouts. Left as it is: in a window too narrow for both pages the strip has two
"+"; asking for the sidebar there hides the other page until there is room.

**Scroll bars and the middle button (2026-12-20, evening): done.** In this folder (uncommitted) and in `dist\Common.exe`; the branch
`scrolling` in `target\paused\scrolling.bundle`. Anything new that scrolls goes through `cb_ui_kit::scrolls(div().id(..))` (with
`.tracked(&handle)` if the page moves it) instead of `overflow_y_scroll`; what scrolls by a handle of its own, a list or the text of
an essay, through `cb_ui_kit::around(id, &handle, page)`. Both give the bar and the middle button. Where things are:
`cb-ui-kit/src/scroll.rs` (both, and how fast it goes: `speed`), the look of the bar `theme.rs` (`scroll_bar`), the essay's own
handle `cb-ui-richtext/src/scroll.rs` (`TextScroll`; the length of the text is partly estimated until it was seen, so the thumb
settles a little on the way). In focus mode the bar shows only while the text moves. Tests: `cb-ui-screens/tests/scrolling.rs`.
Not there: the middle button inside the boxes one types in (a thought, a message in a dialogue); those have the bar only. Not
tried: a real mouse in the real program.

**Lesson dialogues with the real model (2026-12-20): done.** In this folder (uncommitted) and in `dist\Common.exe`; the branch
`lessons_ui` in `target\paused\unfinished-2.bundle`. The model made up a quotation, guessed about writers the lesson doesn't
name, wrote essay text and garbled answers. Now every reply, in every dialogue, is checked for made-up quotations
(`cb-dialogue/src/check.rs`, `passes.rs`): written again once, then without the marks. Outside lessons only what is given as
somebody's words counts, not a sentence that is proposed. "idk" gets the lesson's hint and "what is the answer?" its points, both
without the model (`cb-dialogue/src/lesson.rs`); only a message that says nothing else counts as such a request. The conversations
are in `target\paused\lesson-talks\` (tool: the example `lesson_talks` of cb-core). Known limits of the 9b model: wrong steps in
the MU puzzle and about omega-consistency, invented details ("his sixth letter"), and "What am I missing?" sometimes gives a point
away. "Think first" took 42 to 96 s in a lesson and was no better. One test of cb-core (the deeper model) needs free memory: it
fails while a real model is loaded.

**Book lessons (2026-12-19, night): done.** In this folder (uncommitted) and in `dist\Common.exe`. The database is at version 6; an older build refuses it,
and a copy from before is in the backups folder. Where things are: the file format `cb-text/src/lessons/`, the core
`cb-core/src/lessons.rs`, dialogues about an idea `cb-dialogue/src/lesson.rs`, the pages `cb-ui-screens/src/lessons/`, what is begun
from an idea and the ways back `cb-ui-screens/src/from_lesson.rs`. Lessons that come with the app: `assets/lessons/`, listed in
`cb_text::lessons::INCLUDED`. The ones on
Gödel, Escher, Bach quote nothing (the book is in copyright) and were written and checked without its text; least sure are what
the end of Chapter VIII says of consistency proofs, the order of teams, signals and symbols (XI), explicit Henkin sentences
(XVI), the names of the Church-Turing versions (XVII) and the forecasts (XIX). Full test run: 2,168 passed. Not tried: the dialogues with a real model (does it invent quotations, or
give the points away?).

**The big batch (2026-12-19): done.** Groups 2 to 5 of `docs/TODO.md` are built, merged and in this folder, uncommitted since
`3cca9bf`. Full test run: 1,933 passed, 8 failed; after the fixes all 544 tests of the affected crates pass. The release
build was tried on a throwaway folder (`CB_HOME`): second start, daily backup, restore, moving the essays folder, and
Ctrl+Alt+J from another program. It is `dist\Common.exe`.
- Where things are: the trash is `trash.rs` in cb-core and cb-docs; the essays folder is `essays_folder.rs` (core) and
  `relocate.rs` (docs); the shortcut is `app/common/src/anywhere.rs`; footnotes are `notes.rs` and `edit/notes.rs` in
  cb-richtext; related notes by shared words are `cb-enrich/src/words.rs`; quotations are `cb-text/src/quotation.rs`.
- PDF export starts Edge without `__COMPAT_LAYER`, which Explorer sets and which makes Edge start itself again.
- The whole message (2026-12-19, after the batch): `DialogueScreen::fit_composer` sizes the box, `place`/`go_to_last` scroll
  the transcript, and `DialogueView::seed_text` (was `seed_preview`) holds the whole note or passage. For pictures:
  `CB_BAR=typing|long|passage` (dialogue), `ask` (essay); `CB_SEEN=1` shows the window. The capture box grows too
  (`CaptureOverlay::fit`), and its own window with it; `CB_SCREEN=capture-window` opens that window.
- Never tried with a real model: how fast and how good the new one-request notes are. Not tried by
  hand either: the model downloads, and a Word file with footnotes opened in Word.
- Run the whole test suite with `-j 5`, and never while a game is running: otherwise the compiler runs out of memory
  and fails with strange errors ("invalid metadata files", "internal compiler error", os error 1455).

**Calmer look and six requests (2026-12-18):**
- Window: light and dark themes, four text sizes, panels closed by default, no AI machinery (`docs/TODO.md`, group 6).
- Essays: an essay's title is its file name. `Library::retitle` renames, `trash`/`restore` move it to `.trash` and back; in
  cb-core the `doc_files` lock keeps saves, renames and deletions apart. The sidebar (`Workspace::essays`) lists what
  `recent_docs` knows, newest first, whatever is open. Closing a tab (`EssayScreen::save_the_rest`) and the window
  (`save_open_essays`, `save_open_note` in `main.rs`) saves what the timer had not.
- Capture box: what was typed stays (`save_draft`, `capture::load_unkept`).
- Dialogs: shortcuts for pages do nothing while one is open (`workspace::page`), and nothing behind it takes the keyboard
  (`focus_page`).
- Readings: `cb_rank::Topics` decides whether a hit is about the note at all; a note written offline waits and is searched
  later (`find_reading`, `resume_offline`).

**Before that (2026-12-15 and 16):** research, a benchmark of the models, the design (`DESIGN.md`), the approved Studio mockups
(`mockups/project/Studio-*.dc.html`), the crates without a window, and a first working prototype. The tag
`full-rigor-checkpoint` (`dda7688`) is the last state in which every part had been reviewed by someone who tried to break it;
what came after was built faster, with fewer reviews (`git diff full-rigor-checkpoint` shows all of it).
