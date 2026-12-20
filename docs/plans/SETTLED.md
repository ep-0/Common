# What is settled for the four new pieces (2026-12-19)

The plans are depth.md, folders.md, reading-format.md, reading-person.md; verdict.md is the critic's report with the combined plan for lessons. Where they differ, this page counts first, then verdict.md (problems, "Fix", `cut`, `reading_merged`), then the plan. Shared types, calls and empty places are in the tree already (tag next-start): cb-types/src/{depth,working,shelf,lessons}.rs, the changes to dialogue.rs, entry.rs, events.rs, settings.rs, trash.rs, ids.rs; cb-api/src/api.rs; cb-core/src/{shelf,lessons}.rs; cb-api/src/fake/{shelf,lessons}.rs; Screen::Lessons with ui/cb-ui-screens/src/lessons.rs; TabState::LESSONS; SessionState::folders_open (Vec<PathBuf>, below the essays folder).

Facts about the person's PC: dialogues run on qwen3.5:9b at about 36 tokens a second; a plain reply takes 1 to 14 seconds; one "better answer" took 82 seconds (2,567 tokens, 8.7 s of it loading). No deeper model is set up.

## Progress and depth
- The four steps and their words are in depth.rs. The order of work: Scheduler::profile and the budget fix; progress; depth.
- No "Just for the next answer". "Answer again" stands only in the menu of the last reply.
- Limits are a safety net, not the normal path: Think first 90 s or 3,000 tokens of thinking; the rewrite 60 s; the notes are handed over only for "Answer now" and when the net catches.
- Take your time: three lines of approach in one call, one draft from the best of them with longer thinking (150 s or 5,000 tokens; the deeper model if one is set up and can load), the objection with a short thinking, the rewrite. No second draft, no comparisons.
- "Answer again": the old reply stays live until the first whole draft of the new one is stored, in the same transaction that hides the old one. Stopped or failed before that, the new turn is the one that goes. No bring_back.
- Loading and waiting are shown and stop the work clock. Replies that use the deeper model keep it loaded until the last of them is done.
- First guesses: tokens divided by speed, the speed stored for the model, else the scheduler's, else 36 tokens/s for a 9B and 65 for a 4B.

## Folders
- Cut as in verdict.md: nothing brought in from outside the essays folder, no picking of several essays, no dragging of folders, no unfolding while hovering, no sorting by name, no folders in Ctrl+P, no path-length rules, no virtual list.
- Kept: folders in the sidebar, folded, remembered; make, rename, delete and bring back, "Show in Explorer"; an essay or a folder moved by "Move to…", an essay also by dropping it on a folder or on "Essays"; a new essay in a folder; essays put in, moved or renamed in Explorer appear when the window comes back to the front; the folder's name before the title on the essay page.
- 10 essays per folder, then "Show all"; at most 200 drawn, then "Show more". Rows stay focusable as today, with arrow keys on top.
- Matching what moved outside: by equal text; by equal name only if the two texts also share at least half their words, and never for an untitled name. A folder that can't be read is never an empty one.

## Lessons
- reading_merged in verdict.md, all nine steps. The how-to page is A3 of reading-format.md with the two changes named there.
- The lessons that come with the app are for Descartes' Meditations. Somebody else writes them; until then the file assets/lessons/example.md holds the Hume text (A4 of reading-format.md). Tests take titles and numbers from the course they read, never from that file by heart.
