# To-do

Goal: a writing app people would pay for. Written 2026-12-18 from the code, the app's logs, seven real notes and a look at every screen.

**The test for every item:** does it help someone think or write, and can they ignore it when they don't need it? If not, it doesn't go in.

Size: **S** small, **M** medium, **L** large. Work top to bottom.

**Priorities set on 2026-12-18:** carry on with groups 2 to 5. Leave group 7 ("Ready to sell") alone until asked.

## 1. Rebrand to "Common"

- [x] **Rename everything people see** (S): window, sidebar, welcome, settings, program file, and the name sent to the websites we search. The name is kept in one place in the code (`crates/cb-types/src/brand.rs`) so it's cheap to change again.
- [x] **Move existing notes safely** (M): the first start copies the old notes and settings to the new name, checks the copy, and leaves the old ones alone. Essays stay in `Documents\Common Book` for anyone who has that folder, because drafts and recent files point to them there; new installs use `Documents\Common`.
- [ ] **Check the name before paying for a logo or domain** (S): "Common App" is a registered trademark for college-application software, and it is best known for its essay. An essay-writing app called Common will compete with it in search and could draw a legal objection.

The app is **Common**, and the notes section inside it stays **Common Book**.

## 2. Fix what is broken or untrue

- [x] **Replies in a dialogue stop mid-sentence** (S): after two seconds the engine marked a reply as partial, and the screen took that for finished and stopped looking. A reply may now also be twice as long.
- [x] **Show a reply only when it is complete** (S): "Thinking..." until then, and a note under a reply that hit the length limit.
- [x] **When a reply fails** (S): it is tried once more without asking. After that the text that came stays, with one plain sentence under it and "Try again". A reply at the length limit is finished by itself, in the same turn, and one that stalls or was cut off by closing the app never says "Thinking..." for ever.
- [x] **No empty message bubble** (S).
- [x] **Choosing a way to discuss starts the discussion** (M): the AI opens in the mode that was picked, about the passage, the note or the point the dialogue has reached. With nothing to go on, a ready-made first line stands there at once, with up to three recent notes to begin with. Text in the box is sent in that mode instead; plain discussion says nothing by itself.
- [x] **Remove dialogues** (S), asked for on 2026-12-18: right-click, F2 or the Delete key in the sidebar, or "⋯" in the dialogue, with Undo. Its tab closes, a reply being written stops, and essays and notes made from it stay.
- [x] **Daily backups, and a way to restore them** (M): made once a day while the app is open; Settings, Backups lists them, goes back to one at the next start (backing up what is there first), and brings in the notes of an older `CommonBook` or `Common` folder. If the notes can't be opened, the app offers the newest good backup.
- [x] **Settings that can be changed** (M): besides theme and text size, where essays are kept (with or without moving the ones there are, at the next start), which sites are searched, working offline, and the capture shortcut. The Reading panel says when Offline mode is on, with "Turn off".
- [x] **Related notes** (M): until the small model for matching by meaning is there, notes are related by the telling words, names and tags they share (three at most, none rather than poor ones); notes that had none get theirs at the next start. Settings, Local AI says so and offers the model ("Get it"); once it is there, existing notes are read in the background and matched again.
- [x] **Three good readings, not twelve** (S): three are shown, the rest (eight at most) behind "More", and none when nothing shares the note's topic. When no site can be reached the note says so, with "Try again", and is looked up again at the next start. Notes that already have their readings keep the old ones until "Look again" exists (group 4).
- [x] **Treat self-published uploads with suspicion** (S): works on ResearchHub, OSF, Zenodo, Figshare, Preprints.org, SSRN, viXra, Academia.edu and the like are left out unless a journal, press, encyclopedia or library has them too (then the link goes there); PhilArchive, PhilPapers and arXiv preprints stay from 10 citations on.
- [x] **One copy of the app at a time** (S): opening it again brings the open window to the front, with the essay it was given, if any.
- [x] **Say exactly what goes online** (S): the welcome page and Settings say it in the same words, with the switch next to them. A note can be made private in its menu; nothing about it is looked up then.
- [x] **Visible flaws** (S): blank logo on the welcome page, "Ctrl P" spilling out of the search box, sidebar filters that did nothing, message box out of line in dialogues.

## 3. A writing app first

It has to be worth using with the AI switched off.

- [x] **Export to Word and PDF, and print** (M): in the essay's ⋯ menu and in the palette; Ctrl+Shift+E for Word. PDF is made by the Edge that comes with Windows.
- [x] **Spell check** (M): words the dictionary lacks get a quiet line; a right click corrects, adds or ignores them. Words of philosophy are known. On or off in the palette and in Settings.
- [x] **Find and replace** (S): Ctrl+F finds, Ctrl+H also replaces: this one or all of them (one Ctrl+Z brings them all back), with match case and whole words.
- [x] **Reopen where you left off** (M): the same tabs with the same one in front, the same place in each essay, and the sidebar as it was. What is gone is left out; an essay the app is started with comes on top.
- [x] **Footnotes and a bibliography** (L): Ctrl+Alt+F writes a footnote; a quote or a reading brings its source in one, in full the first time and short after that; "Add bibliography" lists the works cited. Chicago, MLA or APA in Settings; real footnotes in Word.
- [x] **Essays you can name, find and delete** (M): click the title, press F2 or right-click in the sidebar; the sidebar lists every essay whatever is open; a middle click closes a tab; closing a tab or the window saves the last words.
- [x] **Titles with any character** (S): the title stays as it was typed and the file name is made from it, without what Windows forbids. A file renamed in Explorer goes by its new name.
- [x] **No stray files** (S): a new essay gets its file with its first word and is called by its first line until it is named; an empty one leaves nothing behind when it is closed.
- [x] **Focus mode** (S): F11 leaves the page alone over the whole screen; F11 or Escape brings everything back. Also in the essay's menu and the palette.

## 4. From thought to essay, with less friction

- [x] **Capture from anywhere** (M): Ctrl+Alt+J opens a small box over the browser or a PDF, then returns you to what you were doing. Settings, Writing changes the shortcut or turns it off.
- [x] **A thought is never lost halfway** (S): closing the capture box, by accident or to look something up, keeps what was typed. The next one starts with it, also after a restart.
- [x] **A "better answers, longer wait" switch** (M), asked for on 2026-12-18: "Better answers" in the message box, off by default. The AI thinks first, then checks its own draft, with the larger model if one is set up; it says how long that usually takes and can be stopped. `crates/cb-core/examples/compare.rs` writes both kinds of answer side by side, to judge whether it is worth the wait.
- [x] **See your whole message** (S), asked for on 2026-12-19: the message box grows with the text (so do "Ask about this section" and the box for capturing a thought, with its window), a sent message and the beginning of its reply are scrolled into sight, and a long note or passage under discussion has "Show all".
- [x] **"Look again" on a note** (S): next to "Further reading" and in the note's menu. The old readings stay until there are better ones.
- [x] **Recognise quotes** (S): a note that is a quotation with its source ("…" — Seneca, *Letters*, 13; "…" (Seneca, Letters); words with a last line that starts with a dash) gets the author, work and place by rules, without the model, and is never reworded. Inserted into an essay, the source stands under the words.
- [x] **One-at-a-time inbox** (M): "One at a time" on the Inbox page, or "Go through new notes" in the palette: keep (K), edit (E), use (U) or archive (A) each new note, Backspace goes back.
- [x] **Show which notes are already in an essay** (S): a small page icon, "Used in: On time", on the open note and in the list for inserting one. It goes when the passage is deleted.
- [x] **Trash and archive you can open** (S): a Trash page (next to Settings at the bottom of the sidebar, or Ctrl+P) lists deleted notes, essays and dialogues; each can be restored or deleted for good. "Archived" on the notes page shows archived notes.

## 5. Speed

Already good: the window opens in under half a second. A test starts the core with 2,000 notes (`crates/cb-core/tests/quick_start.rs`) so it stays that way.

- [x] **Notes ready in under 10 seconds** (M): one model on the graphics card now reads, rewords and plans the search in one request (it took two, the first of them on the processor), and the capture box warms up that same model. Expected: 6 to 9 seconds, 5 to 8 more if the model has to load first. Not measured yet on the real PC: the log says how long each note took ("note read and reworded", "reading found for the note").
- [x] **Show each part as it arrives** (S): a new note shows at once, with a quiet "Rewording…" where its tags will be, then the rewording, then the readings; "Looking for reading…" stands in the Reading part meanwhile. Related notes now come before the readings, so that nothing moves when those arrive.
- [x] **Stay out of the way** (S): new notes wait while the PC runs on battery or another program fills the screen, say so, and go on by themselves; what you ask for is never held back. The graphics memory is freed after ten idle minutes, and at once for a game. Settings, Local AI turns the pausing off.
- [x] **Work on ordinary PCs** (L): without a suitable graphics card one small model that fits does all the work. Without any, notes wait as written, related notes are matched by words, and Settings, Local AI downloads a model.

## 6. A calmer look

- [x] **One set of filters** (S): only the one on the notes page is left.
- [x] **Real toolbar icons with tooltips** (S).
- [x] **Side panel closed by default** (S): in essays and notes it opens when asked.
- [x] **Hide the machinery** (S): no model names, speeds, note counts or sparkle icons. Settings keeps them behind "Details", and the sidebar mentions the AI only when it isn't running.
- [x] **Simpler start to a dialogue** (S): one box asking what's on your mind. The six modes are in a small menu in the box.
- [x] **Light theme and text size** (M): dark, light or matching Windows, and four text sizes, in Settings.
- [x] **Names for every control** (M): a test checks that screen readers get one on every main screen.
- [ ] **Say when a note waits for another program** (S): while another program keeps its own model on the graphics card, new notes wait for it, but still say "Rewording…".
- [ ] **Try it with a real screen reader** (S): an hour with Narrator and NVDA, writing a whole essay without a mouse.

## 7. Ready to sell

- [ ] **Installer, signature and updates** (L): none exist. Without a signature, Windows warns people not to run the app.
- [ ] **Setup without homework** (L): today a buyer must install Ollama and Qwen themselves. Do it for them, with the download size shown, a progress bar, and "skip for now".
- [ ] **Dependable search** (M): OpenAlex now expects each user to have a key and allows very little without one. Make sure readings still work without it.
- [ ] **Review the risky parts properly** (M): start with renaming, deleting and saving essays, whose independent check on 2026-12-18 was stopped before it finished. saving, backup, deletion and the data move were built quickly. Check them against `full-rigor-checkpoint` before anyone else trusts the app with their writing.
- [ ] **Licences and crash reports** (S): include the third-party notices, confirm each source allows use in a paid product, and send crash reports only with permission.
- [ ] **Price** (decision): a one-time purchase fits an app that runs on the buyer's own PC.

## Proposed on 2026-12-19

1 to 17 are built (2026-12-19). 18 and 19 were not chosen. Numbers as in the conversation. What a review found is fixed
([`plans/review-left.md`](plans/review-left.md)).

Gaps found in the code:

1. **Never overwrite changes made elsewhere** (S): `save_to` replaces the file without looking; `check_external_change` is a stub.
2. **Earlier versions by themselves** (S): essays keep a version only on an explicit save.
3. **Edit any note** (M): text only in "One at a time"; title, tags, kind and source nowhere.
4. **Copy from a dialogue** (S): its text can't be selected or copied.
5. **All notes in the list** (S): it ends after the newest 100; search finds the rest.

From dialogue to writing:

6. **Keep what you worked out** (M): pick points from a dialogue to keep as notes, own words marked as such. `harvest` and `save_insights` exist in the core.
7. **Change your last message** (S): correct it and get a new reply.
8. **A critical reader** (M): questions and objections beside the passages of a draft, never rewritten sentences.

From notes to essay:

9. **Notes set aside for an essay** (M): a list per essay, beside the page. `collections` exist in the core.
10. **Start an essay from notes** (S): pick several; they are laid out in order with their sources as footnotes.
11. **Outline** (M): headings beside the page; click to go there, drag to move a section.
12. **Cuttings** (S): put a passage aside with its essay instead of deleting it.

Capture and reading:

13. **Capture what is selected** (M): the shortcut brings the selected text of a browser or PDF into the box, with the page as its source.
14. **Reading list** (M): mark further reading "to read"; a note written from there has its source already.
15. **An old note to return to** (S): one earlier note on the start page, easy to ignore.

The page itself:

16. **Proper quotation marks and dashes** (S) while typing.
17. **Font, text size and line width of essays** (S).
18. **Read aloud** (M): Windows' own voice reads the essay.
19. **British spelling** (S), and other languages later.

## Asked for on 2026-12-19

All four are built (2026-12-19). Designs: [`plans/SETTLED.md`](plans/SETTLED.md); where the
code is: [`RESUME.md`](RESUME.md).

1. [x] **See that the AI is working**: while a better answer is written, a sign of life that comes from the model itself, which
   step it is at, time passed and time expected.
2. [x] **How thorough an answer is, as a scale** instead of the switch "Better answers", chosen by how long one wants to wait.
   Measured on this PC: qwen3.5:9b writes about 36 tokens a second; plain replies took 1 to 14 s, the one better answer 82 s
   (2,567 tokens, most of them thinking).
3. [x] **Folders for essays**, in the sidebar: make, rename, delete and bring back, move by dragging or "Move to...".
4. [x] **Guided reading** ("Lessons" in the sidebar, with lessons on Descartes' Meditations and on Gödel, Escher, Bach): going through a book chapter by chapter with lessons written in advance, discussing its ideas, and
   turning them into notes and essays. First the infrastructure: a format for lessons, the pages, the discussion.

## Asked for on 2026-12-20

1. [x] **Two pages side by side**, a lesson beside the essay for example, arranged by dragging the tabs at the top.
2. [x] **A scroll bar** wherever something is longer than its place, and **scrolling with the middle button**: hold it and drag, or
   click and move the pointer.

## Proposed on 2026-12-20

Taken from notable writing and research programs, checked against the code. Numbers go on from the list of 2026-12-19. Chosen on
2026-12-20: all of these. 28 to 34 (revising, sources) were turned down; don't propose them again. Order of work: 20, 23, 24; then
27, 21, 26; then 22, 35, 25; then 36.

While drafting:

20. [x] **Mark a gap and keep going** (S; Ghost, Buttondown): "find the passage in Kant" as a tinted gap in the text; step through them
    later; one line before export if any are left. Not with `[[`, which is kept for note titles. Ctrl+Shift+G marks one, Ctrl+G
    goes to the next.
21. [x] **Remarks to yourself in the margin** (M; Scrivener): beside a passage, left out of exports. Ctrl+Alt+M; on a narrow page
    a small mark in the margin opens it.
22. [x] **What have I written about this?** (M; the Remembrance Agent, 1996): one key, for the paragraph being written. Ctrl+Alt+W:
    "From your essays" under the related notes, three paragraphs at most, each opening its essay at that paragraph.

Seeing the argument:

23. [x] **Numbered premises** (M; org-mode): "(2)" in the text follows its premise when the order changes, also in Word and PDF. Built
    like the footnote marks (`crates/cb-richtext/src/notes.rs`). Ctrl+Shift+6, and "(2)" typed in the text refers to one.
24. [x] **Follow one word** (M; org-mode): the essay folds to the paragraphs with "substance" in them. Ctrl+Shift+F on a word.
25. ~~**What each paragraph says**~~ (M; a research editor, UIST 2022): built, tried and taken out again on 2026-12-20. On twelve
    hard paragraphs qwen3.5:4b gave 5 right lines and qwen3.5:9b 7; both sometimes turned a claim round ("some broken promises"
    became "broken promises"). Taken out at the user's word, with the writer's own lines; database step 11 removes its table.
26. [x] **The argument in steps** (M; Argdown): premises and conclusion written out, each joined to the sentence that states it.
    The Argument tab beside the essay.
27. [x] **Objections that stay until answered** (M; Argdown): kept from the critical reader, a dialogue or one's own head, each with the
    paragraph that answers it. The critical reader's "Keep", and "Keep as an objection to the essay" on a dialogue's reply.

From notes to essay:

35. [x] **Questions that gather notes** (M; Tinderbox): an open question collects the notes that bear on it, a few good ones.
    "Bears on this" in place of Related on a question: leave one out, add one by hand, or make an essay from them.

A large one, to decide by itself:

36. [x] **Read the book beside the essay** (L; Zotero): a PDF on one side; a marked passage becomes a quotation with its page and
    footnote. Ctrl+Alt+O or "Open a PDF…"; select words, then Ctrl+Enter quotes them. What was missing then came with 43 and 45.

Looked at and left out: writing forward only, first sentences only, showing only the joining words, a register of one's positions,
chains of notes, definitions on hover, questions for each kind of argument, original and translation in step, a timetable for
reading.

## Proposed later on 2026-12-20

Chosen the same day: 37, 38, 41 to 45; done, tested and installed on 2026-12-20, in `master` (see `RESUME.md`).
Turned down, and not to be proposed again: 39 logic and Greek symbols, 40 honest
quotations, 46 notes as plain files, 47 Zotero and BibTeX, 48 a book from essays, 49 LaTeX, 50 blind review. Already there, so not
proposed: typewriter scrolling, citation styles.

37. [x] **Where I stopped** (S): "Leave a note for next time" (Ctrl+Alt+L, or the essay's ⋯ menu) keeps one line with the essay. It
    stands above the text when the essay is next opened, until one types or closes it. Never asked for on closing; never in the
    file or an export.
38. [x] **The same essay on both sides** (M): "Show this essay beside" opens a copy for reading on the other side: it follows the
    writing, keeps its own place and cannot be typed in. Not brought back after a restart.
41. [x] **From the quotation back to the book** (S): "Open the book at this page" in the right-click menu of a quotation from a book,
    or of its footnote: the book opens beside the essay at the quoted words.
42. [x] **Stephanus and Bekker numbers** (M): a quotation from Plato or Aristotle is cited as *Republic* 514a or *Metaphysics*
    1028a10–15 when the margin numbers are clear; otherwise by page.
43. [x] **Scanned books** (M): pages that are only pictures get their words from Windows' own text recognition, on this PC, so they
    can be selected, found and quoted. What was read is kept for the next opening. Tried on a real 1907 scan.
44. [x] **EPUB beside the essay** (M): "Open a book…" takes .epub too; quoted with the book or chapter ("bk. VII", "bk. I, ch. 2").
    Selection actions now include "Keep in Common Book" and "Discuss" alongside "Quote in essay" and "Mark".
45. [x] **Finish the book reader** (S): PDF and EPUB files dropped on the window open; a quoted book is a work like other sources,
    cited in the chosen style and listed by "Add bibliography".

## Added on 2026-12-21

Focused additions borrowed from strong writing and thinking tools, each ignorable until asked for:

46. [x] **Paragraph focus dimming** (S; iA Writer / Ulysses): dim paragraphs outside the current selection while drafting (`Ctrl+Shift+D`, essay `⋯` menu, Settings -> Essays).
47. [x] **Two unrelated notes** (M; Zettelkasten / Oblique Strategies): "Pair two" in Common Book (`Ctrl+Alt+R` or Command Palette) sets two distant notes side by side to spark a new essay or dialogue, with "Draw another" (`R`) and no AI required.
48. [x] **Quiet essay word target** (S; Ulysses / Scrivener): "Target length…" in the essay's `⋯` menu or Command Palette sets a per-essay word target saved in `session.json`; the status bar quietly reads "420 of 1,500 words" or "1,500 of 1,500 words · reached".
49. [x] **Working pinned notes** (S; Bear): pinning a note in Common Book now floats it to the top under a quiet "Pinned" heading across non-archived views, with matching SQLite and `FakeCore` ordering.
50. [x] **EPUB Keep & Discuss** (S): selecting words in an EPUB now offers "Keep in Common Book" and "Discuss" in the toolbar and right-click menu, matching PDF books.
51. [x] **YouTube videos beside the essay** (M), asked for on 2026-12-21: "Open a YouTube video…" (`Ctrl+Alt+Y` or Command Palette) takes a link and plays it in YouTube's own player in the video tab, with the same pausing while typing, timestamps and notes as a video file. Other sites were left out for now ("Just YouTube for now").
52. [x] **The time in the video beside what is written** (M), asked for on 2026-12-21: each paragraph begun while a video is open gets the time in the right margin of the page; a click plays the video from there. "Time links: On/Off" beside "Auto-pause", in the Command Palette and in Settings → Video. Chosen from three pictures: B, in the margin.
53. [x] **Tab indents a line** (S), asked for on 2026-12-21: at the start of a line it indents it, over a selection every paragraph; Shift+Tab takes it back.

54. [x] **Courses with videos and texts** (L), asked for on 2026-12-22: a lesson can have videos and web pages or PDFs, which open beside notes that have the headings already, and questions to check oneself. Two courses in physics for a beginner come with the app: *Getting ready for physics* and *Mechanics*, along MIT 8.01SC, with the readings in MIT's own book. Chosen from three pictures: B, step by step.

## Later, if people ask

Videos from other sites than YouTube. Import from Kindle highlights or a folder of Markdown files. Notes grouped into folios. A phone companion for capture.

## Not doing

- Writing or continuing the user's essay. The AI asks, rewords notes and suggests reading; the essay stays the writer's own.
- "Improve this" buttons, AI badges, or a chat box on every page.
- Confidence scores, statistics, streaks or a graph of connected notes.
- Accounts, cloud storage or collaboration in the first version.
