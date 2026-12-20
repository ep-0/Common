
## [must fix] depth: Loading the deeper model is invisible, and that is the longest silent stretch in the whole feature. The engine awaits `enter_deep` (drain the lanes, unload, load the model) before any job exists, and that function sends no event. The line would stand at "Starting…" for 10 to 30 seconds or more and count that time as work, so the learned times are wrong too.
Evidence: Plan, behaviour 5: "Getting the AI ready… holds from Loading until the first piece". Talk lane, crates/cb-dialogue/src/engine.rs:888 `models()` awaits enter_deep/leave_deep; crates/cb-llm/src/scheduler/deep.rs `enter_deep` emits no GenEvent.
Fix: In `models()`, set the tracker to Loading and pause its work clock before entering or leaving the deeper model; set it back to Reading when the call returns. Do not rely on GenEvent::Loading alone. Test with a scripted backend whose load takes 10 s.

## [must fix] depth: A quick reply in another dialogue closes the deeper model between two passes of a long one. The remaining passes then run on the usual model with limits planned for the other one, and the time is stored under the wrong model. The plan presents this interleaving as harmless.
Evidence: Plan, behaviour 23: "A message in another dialogue gets its turn between two passes of the long reply". Talk lane, engine.rs:888: a reply that isn't deep calls `leave_deep()` whenever deep is active; deep.rs `close_deep` unloads; router.rs `route()` ignores the Deep role once it is off.
Fix: `Active` records that its reply uses the deeper model. While any running reply does, other replies, "Keep what you worked out" and the critic ask for [Deep, Primary] and do not close it. Leave deep only when no running reply uses it. Record a time only if every pass ran on the same model.

## [must fix] depth: `bring_back` can return a half reply as a whole one, and after a crash it doesn't work. (1) Superseding overwrites the old status, so the store can't know what to restore; "Try again" after a stopped reply also goes through `regenerate`, so a broken-off reply would come back as Complete. (2) The plan looks for "a Streaming turn without text" at start, but the running text is saved every 2 seconds with status 'partial'. The earlier answer would stay hidden, against behaviour 21.
Evidence: Plan, DATABASE: "sets it Complete again and marks `new` superseded … the same at start for a Streaming turn without text". crates/cb-store/src/repo/dialogues.rs:271 (`supersede`), :191 (`checkpoint_turn` sets 'partial'), :511 (`repair_interrupted`); talk lane engine.rs:1042 (`regenerate` supersedes at once).
Fix: Never hide the old reply early. `regenerate` appends the new turn and leaves the old one live; `view()` leaves out the old one while the new one is being written. The transaction that stores the first whole draft also supersedes the old reply. Stopped or failed before that: the NEW turn is superseded. At start, an interrupted assistant turn that follows the same user message as a live assistant turn gives way to that one. `bring_back` is then not needed.

## [must fix] depth: The budget bug the plan mentions exists today and must come first, not as a side effect of a later step. The engine fits the prompt to the model in the settings (9b, 16,384), while the scheduler runs the fitted one (4b, 8,192 when the 9b isn't installed). Long dialogues then fail with "This dialogue has grown too long". With thinking on, only 3,441 of the 8,192 tokens are left for the prompt, so this happens early.
Evidence: crates/cb-core/src/fit.rs; talk lane engine.rs:701 `model_and_budget` reads the settings; assemble.rs ContextBudget: room = num_ctx − 4,096 (thinking) or 1,200 − 8%.
Fix: Do `Scheduler::profile(role)` and its use in `model_and_budget` and `view()` as the first commit, with a test: fitted 8,192, settings 16,384, a long dialogue, no overflow.

## [should fix] depth: Ending the thinking at 40 seconds and handing over the notes would be the normal path on this PC, not the exception, and nobody has tried it. The cancelled call's work is partly lost and the whole prompt is read again for the next one.
Evidence: Plan: "at most 40 s or 3,000 tokens". docs/TODO.md and RESUME.md: 9b about 36 tokens/s, one better answer 82 s and 2,567 tokens for both passes, so one pass thinks about as long as the limit. docs/DESIGN.md:2699 and :3788: qwen3.5 may not be able to reuse the read prompt. The plan counts 1 s per pass for that.
Fix: Make the limit a safety net: Think first 90 s or 3,000 tokens, rewrite 60 s. The notes are handed over only for "Answer now" and when the net catches. Guesses add prompt tokens ÷ reading speed for each pass.

## [should fix] depth: "Take your time" as planned is a tournament of up to 12 calls (two drafts, four comparisons) judged by the same small model. It is most of the large step, and nothing shows it gives better answers. Even today's "Better answers" has never been compared blind.
Evidence: Plan: "Most calls in one reply: 12" and "This is a reasoned bet, not a measurement".
Fix: First version of the top step: three lines of approach, one draft from the best line with longer thinking (or the deeper model), objection, rewrite. Run `compare.rs` before adding a second draft. Keep the four names in the menu, since the user asked for a scale.

## [should fix] depth: "Waiting…" shows "if Queued is the latest event for more than 700 ms", but a step is only sent when something arrives. A queued job sends nothing more, so nothing would fire at 700 ms; done on arrival instead, it would flicker at every pass.
Evidence: Plan, behaviour 6 against behaviour 2 ("A silent model therefore sends nothing"). crates/cb-llm scheduler.rs `submit` always pushes GenEvent::Queued.
Fix: The engine sends WaitingForOther at once. `WorkingLine` keeps the old words until the new step has lasted 700 ms by its own clock. Test: 10 passes, no flicker.

## [should fix] depth: If Ollama hangs before the first piece, the line says "Reading…" with a running clock for up to 10 minutes. This is the very complaint the user made. The sentence about silence is only promised for thinking and writing.
Evidence: Plan: "nothing received for 15 s in a thinking or writing step"; crates/cb-dialogue/src/reply.rs: 10 minutes of patience to the first piece.
Fix: After 30 s in Reading (a full prompt is read in about 7 s by the 9b) show "The AI hasn't begun yet. You can wait, or stop it." The dots stand still, as planned.

## [should fix] depth: Too many controls for one choice: a menu of four, a submenu for "Just for the next answer", a button that then reads "…, once", and "Answer again" with four entries in two menus.
Evidence: Plan, screens 2 and 3 and behaviour 11 and 12.
Fix: Keep the menu of four in the composer, and "Answer again" with four entries on the last reply only. Drop "Just for the next answer", its state and its tests. Picking a depth takes two clicks, and "Answer again" covers the one-off wish.

## [minor] depth: After a reply by the deeper model, the next "Right away" needs 8 to 10 s to load the usual model again, while the menu says "a few seconds".
Evidence: docs/research/model_benchmark.md: cold load 8.4 s (4b), 9.8 s (9b).
Fix: Accept it. It shows as "Getting the AI ready…", provided the first problem above is fixed.

## [must fix] folders: Matching by file name can hang one essay's versions, cuttings, notes and dialogues on a different text. "Introduction.md" deleted in one folder and an unrelated "Introduction.md" put in another is exactly one candidate on each side. The next save then writes into the history of the wrong essay.
Evidence: Plan, CHANGES OUTSIDE THE APP: "first by equal non-empty text …, then by equal file name. Only when exactly one candidate stands on each side."
Fix: Match by equal text. By equal name only if the two texts also share at least half their words, and never for an untitled name. Otherwise the new file is a new essay and the old one stays listed in grey.

## [must fix] folders: A folder that can't be read looks like an empty one. Every essay in it then counts as gone and can be matched to new files elsewhere. The plan guards only the case where the whole essays folder can't be reached.
Evidence: crates/cb-docs/src/library.rs `build_level`: on an error, and beyond the depth limit, it logs a warning and gives an empty list of children.
Fix: `LibraryNode` gets `unread: bool`. Essays under an unread folder count as present: nothing there is matched, greyed or added. Test with a folder whose listing fails.

## [must fix] folders: Following an essay that was moved outside must happen before the Words lane decides what to write. That code treats a missing file as "write it again at the old place", and it checks for changes made by other programs only at the path it is given. Put in the wrong order, the app makes a second copy, or writes over a text that was changed at the new place.
Evidence: Words lane, crates/cb-core/src/versions.rs `before_writing`: file not found gives Ok(true); essays.rs `save` takes `doc_meta(doc).path`. The plan says only "the next save first looks where it went, then writes there".
Fix: In `essays::save`, under `doc_files`: if the file is missing, call `follow` first, then read the path again, then `before_writing` at the new place. A changed file there must give `changed_elsewhere`, as today. Test: moved and changed outside while open.

## [must fix] folders: Looking through the folder without a lock races with saving a new essay. Between making the file and adding its row, the look sees an unknown file and lists it as a second essay. Reading many texts under the lock would instead hold up autosave.
Evidence: Words lane, crates/cb-core/src/essays.rs:69 `save_new` (create, then open_doc). Plan: "list in spawn_blocking without a lock; … take `doc_files`, check again the paths concerned, pair (texts read …)".
Fix: Read texts and work out pairs before taking the lock. Under `doc_files`, re-read `docs().all()` and the existence of only the files concerned, drop every pair that no longer holds, then write.

## [should fix] folders: A blank "Untitled.md" made by another program is thrown into the app's trash after being opened and closed, because the app takes it for its own unnamed essay.
Evidence: Words lane essays.rs `is_unnamed` (no stored title means `is_untitled(title)`) and `close` with `was_never_written_in`.
Fix: Files found on disk are stored as named by a person (`keep_own_title(c, id, "")`).

## [should fix] folders: "Only rows in view are drawn" isn't possible in the present sidebar. Essays, Common Book and Dialogues share one scrolling column; gpui's uniform_list needs a scroller of its own. A single Tab stop for this list alone would also make it work differently from the rows around it.
Evidence: Plan, SPEED and KEYBOARD; ui/cb-ui-kit/src/workspace.rs `#sidebar-body`, one scroll container with every row a nav_row.
Fix: No virtual list. Folded folders are the limit: 10 essays per folder, then "Show all", at most 200 drawn with "Show more". Rows stay as focusable as today; add the arrow keys on top.

## [should fix] folders: Too much for a first version. Bringing essays in from outside (copy across drives, compare, delete the original) is the riskiest path and answers no request. Picking several essays, scrolling while dragging, unfolding on hover, path-length rules, sort order and folder names in Ctrl+P each cost a step.
Evidence: Plan, steps 7, 9 and 10; "An essay from outside the essays folder … can be moved in. Across drives it is copied, compared, then the original removed".
Fix: See `cut`. Keep: folders in the sidebar, make, rename, move by "Move to…" and by dropping an essay on a folder, delete and bring back, new essay in a folder, files put in from Explorer appear.

## [should fix] folders: Two parts use the same names for different things.
Evidence: Folders: `CoreApi::shelf()`, cb-core/src/shelf.rs, cb-types Shelf. Reading-person: `shelf()` and study/shelf.rs.
Fix: Folders keeps `shelf`. Lessons use `courses()`, `course()` and files named lessons.

## [minor] folders: After this lands, every .md and .txt in the essays folder appears in the sidebar, which may surprise at the first start. The gaps the plan lists in today's code are real: I confirmed that `create_folder` takes no turn and no lock and sends no event, that a failed reading empties the list, the limit of 500, trash origins not rewritten, and `save_new` only at the top level.
Evidence: crates/cb-core/src/api.rs `create_folder`; ui/cb-ui-kit/src/workspace.rs:46, :496; crates/cb-core/src/trash.rs.
Fix: Keep the list of gaps as the first two steps. No message at the first start.

## [must fix] reading-person: The promise that notes from a chapter are never reworded and never looked up online needs an exception in every path that starts work on a note: capture, editing the text, the private switch (it reruns all stages), "look again", resuming after a crash, resuming after being offline. One missed path breaks a promise about the user's privacy.
Evidence: Plan: "It is not reworded, nothing about it goes online". crates/cb-core/src/api.rs:418 `edit_original` and `patch_entry`; crates/cb-enrich/src/enricher.rs `resume_pending`, `resume_offline`, `rerun`.
Fix: Make no new promise. A note from a chapter is an ordinary note made in the capture box, with the same private switch and the same settings as every other note.

## [must fix] reading-person: The lesson text given to the model is too large for the model this PC may be running. 6,400 characters of seed and the rules leave about 600 tokens for the talk itself with the 4b, 8,192 tokens and thinking on.
Evidence: MAX_SEED_CHARS 6,400 (engine.rs); 3,441 tokens of room (assemble.rs); rules about 840 tokens.
Fix: At most 2,800 characters of lesson, built to a fixed order (see the merged plan). Rules and lesson then take about 1,700 tokens, which leaves as much again for the talk.

## [should fix] reading-person: Four answer boxes per chapter with their own drafts table, an editing flag and a hand-over after a crash rebuild the capture box's draft system a second time. It is the place in this plan where words are most likely to be lost or kept twice. Four fixed questions for every chapter, whatever the lesson says, also feel like homework.
Evidence: Plan: table `course_drafts (… slot, text, note_id, editing …)`; "questions 1 to 3 Thought, question 4 Question, the reading box Thought".
Fix: Leave the boxes out. Writing happens in the capture box, which already keeps what was typed. A summary in one's own words is worth a later version.

## [should fix] reading-person: The user asked to move "chapter by chapter over a set of ideas". This plan has chapters and questions, but an idea is no unit one can open, discuss or link to.
Evidence: The user's words; plan, LESSON FILE and screens.
Fix: Take the idea as unit from reading-format.

## [should fix] reading-person: A finished course on Descartes, written from memory, would ship under the app's name. The user asked for the infrastructure and said the lessons would be made beforehand.
Evidence: Plan: "Meditations on First Philosophy … Seven chapters. Lessons by Common"; the user's "I would like the infrastructure in place".
Fix: One small example (a section of Hume), added only when asked for, and checked against the text before it ships.

## [must fix] reading-format: A captured note can be refused by the database. The link row is written in the note's transaction and points to the course with a foreign key. If the lessons were deleted for good, or an older backup was restored, replaying the capture journal fails on that key and the note is not stored.
Evidence: Plan, B. DATABASE: `course_id BLOB NOT NULL REFERENCES courses(id)` and the link made with the note; notes lane, crates/cb-store/src/repo/entries.rs:619 `create_tx`, which the replay uses.
Fix: No link table for notes and dialogues. Where they came from is in `entries.origin` and `dialogues.seed` as JSON and is looked up from there. Only essays get a small table, without a foreign key to courses.

## [must fix] reading-format: A hidden examiner runs before each reply: the small model compares the answer with the lesson's points, and the app counts tries and decides whether two thirds were met. It adds up to 8 s to every reply, works against the new "Right away", is the largest step, and is a mark the reader can't see. Its state is also lost when a message is changed, because the state is rebuilt from the turns.
Evidence: Plan: LessonCheck, "or two thirds of them after one follow-up", "The comparison fails or takes more than 8 seconds"; talk lane crates/cb-dialogue/src/rewind.rs `before` builds a fresh ModeState.
Fix: Leave it out. The reader decides when to go on: the app puts the lesson's next question there when asked, without the model and without stored state. The points are used only when the reader asks "What am I missing?".

## [should fix] reading-format: A sixteenth dialogue mode touches every list, golden text, preset and test of the modes and has about 70 characters to spare under the length limit. The obvious stand-in, Socratic, doesn't fit either: its first phase asks for the meaning of terms whatever the question was, and it may not answer "what does Hume mean here?".
Evidence: crates/cb-prompts/tests/prompts/budgets.rs:19, :254; modes.rs:900 (ALL: 15); modes.rs:159 "Do not give answers" and :167.
Fix: Use the existing Open conversation, which has one phase and no rules of its own, plus a block of reading rules added to the system message when the seed is a lesson.

## [should fix] both reading plans: Two places in the talk code break a dialogue that begins with a question from the lesson. Changing the mode before saying anything hides the AI's first words, and with Open conversation nothing takes their place. The list hides dialogues in which nothing was said only when they have no seed, so each idea that was merely opened would fill the sidebar.
Evidence: Talk lane engine.rs `open_in_mode` (`supersede(id, 1, None)`, `if silent { drop(claim) }`); crates/cb-store/src/repo/dialogues.rs:22 LISTED: `d.seed_kind = 'none' AND …`.
Fix: In `open_in_mode`, for a lesson seed with nothing said, change mode and system message and keep the question. LISTED takes `d.seed_kind IN ('none','lesson')`.

## [should fix] reading-format: The sidebar row appears only after the first book has been added, so nobody finds out that lessons exist.
Evidence: Plan, screens: the row is absent without a book; adding is in Ctrl+P.
Fix: One quiet row "Lessons", always there, without unfolding, between Common Book and Dialogues.

## [should fix] reading-format: Pairing chapters by position when they share half their words can put the reader's work under the neighbouring chapter after an update. The plan admits it (its risk 5).
Evidence: Plan, IDENTITY: "same position when the new text shares at least half of its words".
Fix: Pair by {#id}, else by title without case and punctuation, nothing else. Work without a partner is listed last, under "No longer in the lessons".

## [minor] reading-format: "Keep both", "done" marks, the third way of pairing, and a checked file held in the core's memory between two calls are more than the request needs.
Evidence: Plan: IDENTITY; "keeps the checked text in memory".
Fix: Cut the first three. `check_lessons` returns the text and `add_lessons` takes that text back and reads it again, so nothing is held.

## [minor] reading-format: The example's quotations and paragraph numbers were written from memory. To me they look right, but I had no edition to compare them with.
Evidence: Plan, not_verified: "The Hume quotations, the paragraph numbers … are from memory".
Fix: A person compares them with the text before the example ships; until then it is not offered. Anything that doesn't match is taken out.

## [minor] reading-person: `json_extract` fails the whole query when one old row holds malformed JSON. The plan avoids an index for this reason, but the query itself has the same weakness: the chapter page would stay empty.
Evidence: Plan: "Deliberately no expression index: one malformed old row would…"; `entries.origin TEXT NOT NULL` has no check.
Fix: `CASE WHEN json_valid(origin) THEN json_extract(origin, …) END` in every such query, with a test row that holds junk.

## [must fix] all four: Merging the lanes will conflict on nearly every line of the shared files. Three lanes show whole files as rewritten although the real changes are small, which looks like changed line endings. All four plans build on the merged tree and edit the same files.
Evidence: `git diff ideas-start --stat` against the same with `--ignore-cr-at-eol` in the words, talk and notes lanes: api.rs about 590 lines, fake/core_impl.rs about 1,700, entries.rs about 3,200, against a few dozen. That line endings are the cause is my inference from this.
Fix: Bring all lanes and the main tree to one line ending in a commit of its own, merge, test once, then start on these parts.

## [should fix] all four: The plans change the same types independently: depth removes `think_deeper` from StartDialogue and TurnOptions, while the reading plans set it; all add variants to CoreEvent, Screen, TrashRef or SessionState that every match must handle.
Evidence: crates/cb-types/src/dialogue.rs:142-171; depth "become `depth: Option<Depth>`"; reading-format risk 6.
Fix: One commit first, by one person: all new types, fields, API methods and empty screens for the three features, compiling and with stubs.

# order_of_work
**0. First, alone: merge the five lanes.** Bring every lane and the main tree to one line ending in a commit of its own, merge, run all tests once (`-j 7`). All line numbers in the plans shift after this.

**1. One commit, by one person: shared types and empty places** for all three features, compiling with stubs.
- cb-types: depth.rs, working.rs, shelf.rs, lessons.rs, and the changes to dialogue.rs, entry.rs, events.rs, settings.rs, trash.rs, ids.rs. `think_deeper` becomes `depth: Option<Depth>` here.
- cb-api/src/api.rs and stubs in fake/core_impl.rs and cb-core/src/api.rs; the `Screen::Lessons` arm in workspace.rs and session.rs.

After this nobody needs to touch those files for types again.

**2. Progress, releasable by itself.** It answers the user's first complaint, so it goes before everything else:
- `Scheduler::profile` and the budget fix
- Tracker and `WorkingLine`, with loading of the deeper model shown
- the page stops re-reading the dialogue every 250 ms
- the same line for "Keep what you worked out" and the critical reader

Give this to the user before going on.

**3. Then three side by side:**
- **a) Depth:** passes, the safe "Answer again", the menu. cb-dialogue, cb-prompts, dialogue.rs, dialogue/{depth,copy}.rs, repo/dialogues.rs.
- **b) Folders:** gaps in today's code first (locks, events, refusals, fake equal to core), then shelf and following, then the sidebar, then "Move to…", then trash. cb-docs, cb-core/{shelf,essays,trash,essays_folder}.rs, repo/docs.rs, workspace.rs, workspace/tree.rs, move_to.rs.
- **c) Lessons, steps 2 to 4 and 6 to 7:** parser, migration, core, fake, own pages. Nearly all new files.

**4. Last: lessons, steps 5, 8 and 9**, because they need (a) and (b) in place.

**Where they collide, and who goes first**

| File | Order |
|---|---|
| cb-dialogue/src/engine.rs, cb-prompts/src/dialogue/mod.rs | progress, depth, lessons |
| cb-store/src/repo/dialogues.rs | depth, then lessons (LISTED) |
| ui …/dialogue.rs, dialogue/header.rs | progress, depth, lessons |
| ui …/workspace.rs, workspace/session.rs, palette.rs | folders, then lessons (one row) |
| cb-core/src/essays.rs | folders (`follow`, `save_new`), then lessons (`begin_lesson_essay`) |
| cb-core/src/trash.rs, ui …/trash.rs | folders, then lessons |
| ui …/essay.rs | depth renames `think_deeper` in step 1; folders (breadcrumb, menu); lessons (one command) |
| ui …/essay/critic.rs | progress only |
| ui …/capture.rs, book.rs, repo/entries.rs | lessons only, on top of the notes and reading lanes |
| cb-store/src/migrate.rs | lessons only: 0006. Folders and depth need no migration |
| fake/core_impl.rs, cb-core/src/api.rs, conformance/cases.rs | all three. Keep bodies in own files so only single lines meet |

In (c), put the sidebar row and the session tab in a small commit after folders has rebuilt the list.

**5. Once at the end:** one full test run, pictures in dark and light, the real app against a real folder with files moved in Explorer, ten lesson talks, and the blind comparison of answers (`compare.rs`). That comparison decides whether the top step gets a second draft.

**Sizes as I see them:** progress M, depth M (large with the tournament), folders L even after the cuts, lessons L. Folders is the part where the user's files are at risk, so give it the most careful review.

# cut
**Depth**
- "Just for the next answer" and its "once" state: a second control for one choice. "Answer again" covers it.
- Two drafts and the four comparisons in "Take your time": most of the work, and unproven. Add them only if the blind comparison shows a gain.
- Cutting the thinking at 40 seconds as the normal path: it stays as a safety net and for "Answer now".
- "Answer again" in the header menu: the menu on the last reply is enough.

**Folders**
- Bringing essays in from outside the essays folder: copying across drives and then deleting the original is the riskiest path, and nobody asked for it.
- Picking several essays at once.
- Dragging folders, unfolding on hover, scrolling at the edge while dragging. Dropping an essay on a visible folder stays; "Move to…" does the rest, also by keyboard.
- Sorting by name, folder names in Ctrl+P, rules about path length (a plain message when Windows refuses).
- A list that draws only the rows in view: not possible in the present sidebar, and not needed with folded folders.
- Matching by file name alone: it can attach an essay's history to the wrong text.

**Lessons**
- The examiner before each reply, counted tries, "two thirds of the points": slow, unreliable with a small model, and a hidden mark.
- A new dialogue mode: Open conversation with reading rules does it.
- Answer boxes in every chapter with their own drafts: a second place where words can be lost. The capture box already keeps them.
- Special rules for notes made from lessons (never looked up, never reworded): too many paths to keep the promise.
- A finished course on Descartes: the user asked for the infrastructure. One checked example is enough.
- Link table for notes and dialogues, "done" marks, "Keep both", pairing chapters by position.
- Books without a lesson file, talking about a whole chapter, the person's earlier notes given to the AI, writing lessons inside the app, search in lessons.

Kept although it could be cut: "Go back to the lessons before" and "Save a copy…". Both are small, and they are what makes updating safe.

**The best idea left for later:** from reading-person, a short summary of each chapter in the reader's own words, which together become their own table of contents of the book. It suits this user well, but it needs a safe way to keep drafts first.

# reading_merged
# Lessons: the combined plan

Taken from reading-format: the file, its grammar and checks, the idea as unit, the chapter page, the example, updating. Taken from reading-person: no new dialogue mode, starting without the model, finding work through the origin of a note instead of a link table, one permanent sidebar row, help folded until asked. New: the app asks the lesson's questions, no state and no examiner.

Two texts are used as they stand in reading-format and are not repeated here. Give them to the builder with this plan: A3 (the how-to page) and A4 (the Hume example). Changes to them are listed under "The file".

## What the user gets
A "Lessons" page with books. A book opens as chapters; a chapter holds its ideas. From an idea one can discuss, write a note or begin an essay, and what came out of it stands under the idea. Lessons are made beforehand as one text file, by a person or a strong AI outside.

Words on screen: Lessons, book, chapter, idea. Never course, quiz, progress, score, done. In code: Course for one lesson file, `lessons` for files and modules. The folders part keeps the name `shelf`.

## The file
One Markdown file (.md or .txt, UTF-8) per book.

Header between two lines `---`: needed are `common-lessons: 1`, `work`, `author`; optional `id`, `year`, `edition`, `link`, `lessons-by`. Unknown keys are ignored.
- `# ` title, optional, with text about the book under it.
- `## ` chapter, optional {#id}. Labels: `Place:`, `Read:`.
- `### ` a part: `Argument`, `Idea: title {#id}`, `Terms`, `Connects with`, `Essay questions`, in any case.
- Labels in an idea: `Text:`, `Passage:`, `Question:`, `A good answer covers:`, `Hint:`, `Misreading:`, `Objection:`, `Reply:`. Passage, Question, Misreading and Objection may repeat. Points and hint belong to the question above them, a reply to the objection above it.
- Terms: `- **word**: meaning`. Connects with: `- #id: text` links to that chapter, anything else is plain text.

Lenient: a code fence around the whole file is taken off; BOM and CRLF are fine; labels may be bold, in any case; text without a label counts as Read under a chapter and as Text under an idea.

Limits: 2 MB, 200 chapters, 40 ideas per chapter, 12 questions per idea, 8 points per question, 60 terms per chapter. Characters: title 200, idea text 2,500, question 400, point 240, hint 300, objection, reply and misreading 600, passage 400.

Identity: book = `id`, else slug(author + work). Chapter and idea = {#id}, else slug(title). Slug: lower case, letters and digits kept, the rest one hyphen, at most 60 characters. Unique in the file, or in the chapter for ideas. An id in the file may hold only small letters, digits and hyphens.

Mistakes that stop (all listed, at most 30, by line; nothing is added):
- "This file isn't plain text. Save it as a text file (UTF-8) and try again."
- "This file is too large. Lessons can have up to 2 MB."
- "Line 1: this doesn't begin like a lesson file. The first lines are "---", then "common-lessons: 1"."
- "Line 2: these lessons need a newer version of Common."
- "Line N: the part at the top isn't closed. Add a line "---" after it."
- "The name of the book is missing. Add a line that begins with "work:"." The same for author.
- "There are no chapters. A chapter begins with "## " and its title."
- "Line N: this chapter has no idea. Add "### Idea: " and a title."
- "Line N: this idea has no question. Add a line that begins with "Question:"."
- "Line N: "### Summary" isn't a part Common knows. The parts are Argument, Idea, Terms, Connects with and Essay questions."
- "Line N: two chapters have the id #x. Give one of them another id." The same for ideas, and for equal titles without ids.
- "Line N: an id can have only small letters, digits and hyphens."
- "Line N: "Hint:" has no question before it." The same for points, and for a reply without an objection.
- "Line N: more than 12 questions for one idea." The same for the other limits.

Remarks that don't stop: pictures are left out; HTML is shown as plain text; "Connects with" names a chapter that isn't there.

Changes to A3: "The AI uses them to notice what is still missing." becomes "The AI sees them only when the reader asks what is missing." Add to the good-lessons list: "Put the most important sentences of Text first. In a discussion the AI sees about the first 1,200 characters."
Change to A4: `lessons-by: Common, written with an AI`.

## Parser
crates/cb-text/src/lessons/{mod,header,body,tidy}.rs. cb-text may use cb-types and already has pulldown-cmark; no new dependency.
- `pub fn read(text: &str) -> LessonsRead { course: Option<Course>, problems: Vec<LessonProblem> }`; course is None when a problem stops.
- `HOW_TO` and `EXAMPLE` by include_str! from assets/lessons/how-to-write-lessons.md and hume-personal-identity.md.
- body.rs: `Parser::new_ext(text, ENABLE_HEADING_ATTRIBUTES).into_offset_iter()`. A label counts at the start of a paragraph or after a soft break, outside lists, quotes and code.
- tidy.rs keeps paragraphs, emphasis, lists and quotations and writes everything else as text. Links in the text become plain text.

## Types
crates/cb-types/src/lessons.rs, `CourseId` in ids.rs:
- `LessonRef { course: CourseId, chapter: String, idea: Option<String> }`
- `Course { key, title, work, author, year: Option<String>, edition, link, lessons_by, about, chapters }`, `Chapter { id, title, place, read, argument: Vec<String>, ideas, terms, connections, essay_questions }`, `Idea { id, title, text, passages, questions, misreadings, objections }`, `LessonQuestion { text, covers: Vec<String>, hint: Option<String> }`, `LessonPassage { quote, place }`, `Objection { text, reply }`, `Term`, `Connection { to: Option<String>, text }`
- `LessonProblem { line: Option<u32>, text: String, stops: bool }`
- `LessonsFrom { File(PathBuf), Text(String), Example }`
- `LessonsCheck { text: String, work, author, chapters: u32, problems, known: Option<KnownLessons> }`, `KnownLessons { id, changed: u32, added: u32, gone: u32 }`
- `CourseSummary { id, title, author, year, at: Option<(LessonRef, String)> }`
- `CourseView { id, course, at: Option<LessonRef>, yours: Vec<LessonWork>, can_go_back: bool, deleted: bool }`
- `LessonWork { at: LessonRef, chapter_title, idea_title: Option<String>, what: WorkRef, title, created_at }`, `WorkRef { Note(EntryId), Dialogue(DialogueId), Essay(DocId) }`
- `LessonPlace { at, course_title, chapter_title, idea_title }`
- `LessonSeed { place: LessonPlace, text: String, questions: Vec<LessonQuestion>, next: Option<(LessonRef, String)> }`
- `LessonNow { place, hint: bool, missing: bool, next_question: bool, next_idea: Option<(LessonRef, String)> }`
- `LessonSay { Hint, NextQuestion }`

Elsewhere: `Seed::Lesson(Box<LessonSeed>)` (Seed derives Hash and Eq, so LessonSeed must too); `EntryOrigin::Lesson { place: LessonPlace }`; `DraftCapture.lesson: Option<LessonPlace>` with serde(default); `DialogueView.lesson: Option<LessonNow>`; `TrashRef::Lessons(CourseId)`, `TrashKind::Lessons`; `CoreEvent::LessonsChanged`; `Screen::Lessons { id: Option<CourseId> }` (None is the list); tab kind "lessons". Titles stand in the place so that work can still be named when its chapter is gone.

## Database
crates/cb-store/migrations/0006_lessons.sql, no STRICT (the others have none):
```sql
CREATE TABLE courses(
  seq INTEGER PRIMARY KEY, id BLOB NOT NULL UNIQUE, key TEXT NOT NULL,
  source TEXT NOT NULL, source_before TEXT,
  at_chapter TEXT, at_idea TEXT,
  added_at TEXT NOT NULL, updated_at TEXT NOT NULL, opened_at TEXT, deleted_at TEXT);
CREATE UNIQUE INDEX courses_key ON courses(key) WHERE deleted_at IS NULL;
CREATE TABLE course_essays(
  doc_id BLOB PRIMARY KEY REFERENCES documents(id) ON DELETE CASCADE,
  course_id BLOB NOT NULL,            -- no foreign key: deleting lessons never touches an essay
  place TEXT NOT NULL);               -- JSON LessonPlace
```
Check the exact name and key type of the documents table against 0001/0002 first. The course is parsed from `source` when read (cache the last one in the core). repo/lessons.rs, `Store::lessons()`.

Own work of a chapter: notes by `$.place.at.course` in `entries.origin` where `$.type` is 'lesson'; dialogues by `$.lesson.place.at.course` in `dialogues.seed`; kept insights by `$.dialogue` in origin joined to those dialogues; essays from the table. Always `CASE WHEN json_valid(x) THEN json_extract(x, …) END`. One test pins the JSON of Seed::Lesson and EntryOrigin::Lesson. Nothing in the trash is listed. import.rs copies courses whose id and key aren't there yet.

## API (cb-core/src/lessons.rs, cb-api/src/fake/lessons.rs, conformance cases for both)
- `courses() -> Vec<CourseSummary>`, `course(id) -> CourseView`
- `check_lessons(from) -> LessonsCheck`: reads and checks, stores nothing.
- `add_lessons(text, update: Option<CourseId>) -> CourseId`: reads the text again. An update keeps the old source in `source_before` in the same transaction. A key that is already there without `update` is refused.
- `lessons_before(id)`: swaps source and source_before, so it undoes itself.
- `save_lessons_copy(id, dest)`, refusing a file that exists unless the save dialog confirmed it.
- `remove_lessons(id)`: to the trash. If lessons with the same key were added since, bringing back is refused with "You already have lessons for this book."
- `leave_off(at)`: where the person was.
- `discuss_idea(at, again: bool) -> DialogueView`: the newest dialogue on the idea that isn't in the trash, also one where nothing was said; else, or with `again`, a new one.
- `lesson_say(dialogue, LessonSay) -> DialogueView`
- `begin_lesson_essay(at, title) -> DocId`
- `lesson_of(WorkRef) -> Option<LessonPlace>`

## Discussing (cb-dialogue, cb-prompts)
Starting: `discuss_idea` calls `start_from_point` with Seed::Lesson, mode Open, challenge Gentle, `use_book: false`, `depth: None`, title = the idea's title, point = its first question. It stands there at once and works with the AI off.

Mode: Open conversation. It has one phase and no rules of its own, so it needs no state. The other modes stay in the menu.

The seed text, at most 2,800 characters, built in cb-core and cut at sentences, in this order: book and author; chapter and place; the argument, first 5 steps (450); the idea's text (1,200); passages in quotation marks with their place (350); misreading (250); objection and reply (450). The points of a good answer are never in it.

`READING_RULES` in cb-prompts/src/dialogue/mod.rs, added by `system_message` after the mode's text when `seed_kind == "lesson"` (918 characters, counted):
> Reading a book together. Here the author is a reader who has the book beside them. Call the book's writer by name, never "the author".
> - <seed> is a prepared summary of one idea from the book. It is not the book's own words and not the reader's. Quote only what stands in quotation marks there, exactly. Give no other quotation, page or paragraph.
> - Keep apart what the book says, what can be said against it, and what the reader thinks.
> - When they answer a question, take up what they said: what in it holds, and where the book says something else. Then one thing to think about further.
> - If they have misread the book, name the place and ask what it says there.
> - If they ask what the book means, explain it plainly from <seed>. If <seed> does not say, tell them so.
> - If they disagree with the book, put its best answer once and let them judge.
> - Do not recite <seed>. Do not write their notes or essay for them.

Rules and seed come to about 1,700 tokens. With the 4b at 8,192 tokens and thinking on (3,441 for the prompt) that leaves as much again for the talk. The test limit for COMMON_RULES plus mode stays; add one of 3,400 characters with READING_RULES.

Buttons over the box, at most four, the lesson's first:
- Nothing said since the question, and it has a hint not shown yet: "Give me a hint". The app puts the lesson's hint there.
- Something said since the question, and it has points: "What am I missing?". A shared MoveSpec `lesson_gap`, added to `find_move`. Guide: "Say in one sentence which of these points they have made already, in their words. Then ask one question that leads towards the first one they have not made. Do not state or list the points that are missing." The engine passes the points of the current question in `steer`.
- A question is left: "Next question". None is left and there is another idea: "Next idea: {title}", which calls `discuss_idea`.
- Then the mode's own moves.

All of this is worked out in `view()` from the live turns, nothing is stored. The current question is the last live assistant turn whose text equals a question of the seed. The next one is the first question that isn't in any live assistant turn. Changing a message or answering again therefore needs no special case.

`lesson_say` claims the dialogue, then uses `open_ready_made` with n = next_n, the current mode, the words, and a given sent text: "Give me a hint." or "Please go on to the next question.". It needs `open_ready_made` to take that text as an argument. `model` is None, so "Answer again" isn't offered on it.

Two fixes needed in the talk code: `open_in_mode` with a lesson seed and nothing said changes mode and system message but keeps the question; LISTED in repo/dialogues.rs takes `d.seed_kind IN ('none','lesson')`, so an idea that was only opened isn't listed.

On the page: breadcrumb "Lessons › {chapter} › {idea}", each part opens its page. The seed card is headed "From the lessons". The ⋯ menu gets "Go to the chapter", "Write a note" and "Begin an essay". Keeping what was worked out, depth, the progress line and changing the last message work as in every dialogue.

## Pages (ui/cb-ui-screens/src/lessons.rs and lessons/{list,adding,how_to,book,chapter}.rs)
Sidebar: one row "Lessons" between Common Book and Dialogues, always there, no unfolding, no number. Icon BookMarked; if the icon set's enum lacks it, another book icon, not BookOpen (the Common Book has it). Palette: "Lessons", "Add lessons", and each book by title.

List: title; author and year; "You were at: {chapter}". Button "Add lessons" with From a file…, From the clipboard, How to write lessons. Empty: "Read a book chapter by chapter, and talk its ideas over." with "Add lessons" and "Open the example".

Adding: without mistakes and not known, the book opens at once. A dialog comes only when there is something to say:
- Mistakes: "These lessons can't be added yet", the list, "Copy the list", "Close". The copied list can be given back to whoever wrote the file.
- Known: "You already have lessons for this book. 3 chapters change, 1 is new. Your notes, dialogues and essays stay." Cancel, Update.

How to write lessons: the page as text, with "Copy". To be given to an AI outside.

Book: chapters on the left (220 px; a menu under 900 px), one column of 680 px. From the top:
- title and place; "To read" with the Read text
- "The argument in short", folded
- each idea: title, text, passages in quotation style with their place, the first question, then Discuss ("Go on with the dialogue" if there is one, with "Start again" in its menu), Write a note, Begin an essay; "What the lesson looks for", folded, with all questions and points; then the person's own notes, dialogues and essays, one line each
- "Words used here", folded; "Goes with"; "To write about", each question with "Begin an essay"
- "Lessons by {name}", always, so that their words aren't taken for the book's
- "Next chapter: {title}"
- in the chapter list last, if there is such work: "No longer in the lessons", with the person's own work only

Text size and colours as in the rest. No check marks, no counts. Opening a chapter calls `leave_off`. Alt+Up and Alt+Down change the chapter; headings have heading roles; folds are buttons with expanded state.

Book menu: Open the book's page (only if there is a link), Update from a file…, Go back to the lessons before, Save a copy…, Remove. The link opens directly if cb_types::links allows it; any other https address goes through the reading lane's question "Open this page in your browser?"; anything else isn't offered.

Write a note: `capture::open_about_lesson(source, place, question)`, built like the reading lane's `open_about`: an empty box, the source line with author and work (year only if it is a number), under it "For: {idea}", the question as placeholder. The note's origin is the lesson. No page is filled in: the chapter's place is too wide for a footnote. `with_other` must carry `lesson` along when two drafts become one. Otherwise an ordinary note under the ordinary rules, with the private switch.

Begin an essay: a file named after the question (at most 80 characters, cut at a word, numbered if taken), title stored as the app's own with `keep_own_title`, so that the first line may rename it and a blank one closed leaves nothing behind. The chapter's notes are set aside for it (Folio). Nothing is written into it and the AI isn't asked. The row in course_essays comes last; if that fails the essay stays.

Note page: a row "Lessons: {chapter}" that leads back; plain text if those lessons are gone. Essay: palette command "Go to the chapter".

Trash: kind "Lessons". Deleting for good asks "Delete these lessons for good? Your notes, dialogues and essays stay."

## Failures
AI off: everything works except replies. File unreadable or not writable: one plain sentence, nothing changed. A session tab for removed lessons shows "These lessons are in the trash." with "Bring back".

## Steps
1. Types, API methods with stubs, empty screen (in the common first commit). S
2. Parser, checks, the two texts, golden tests with files as weak AIs write them. M
3. Migration and repository, with malformed JSON, a capture replayed after the lessons were deleted, and import. S
4. Core, fake, conformance. M
5. Engine: seed, reading rules, hint, next question, what am I missing, the two fixes. M
6. List, adding, how-to, sidebar, session, palette. M
7. Book page. L
8. Joins: capture, dialogue header and buttons, note row, essay, trash. M
9. Compare the example with the text of Hume; ten short talks with the 4b and ten with the 9b, reading for invented quotations, "the author" used wrongly and points given away; pictures in dark and light; docs. S

The smallest version worth giving to the user is all nine steps. Steps 2 to 5 can be tested without any screen.

Later, if wanted: a summary of each chapter in one's own words, a chapter list typed in without a lesson file, talking about a whole chapter.

## Not verified
Nothing was built or run. How well the 4b keeps the reading rules. BookMarked in the icon enum. Whether gutenberg.org is on the list of trusted hosts. The exact definition of the documents table. The Hume quotations and paragraph numbers. Line numbers are those of the lanes before merging.
