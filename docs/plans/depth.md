
# summary
Under your message you see what the AI is doing, in plain words, with the time passed and roughly how long it usually takes. Three small dots move only when the AI has really produced something. If nothing comes for a while, it says so. The switch becomes a choice of four: Right away, Think first, Think twice, Take your time, each with a time that the app learns on your PC. More time buys real extra work: several lines of thought, an objection to its own answer, a rewrite. Your choice is remembered, and you can pick another for a single answer. You can say "Answer now", stop without losing a finished draft, or ask for the same answer again, more thoroughly.

# screens
All times in the menus are worked out on this PC (see `data`, Times). The figures in the sketches are examples.

SCREEN 1. DIALOGUE, WHILE THE REPLY IS BEING WRITTEN
The line stands where the reply will appear, under the writer's message (today's `render_state` text). Nothing of the reply itself shows before it is complete.

```
                                   ┌───────────────────────────────┐
                                   │ A heap is nothing over and    │
                                   │ above its grains.             │
                                   └───────────────────────────────┘

 ● · ·  Thinking… 0:42 of about a minute            Answer now


 ┌──────────────────────────────────────────────────────────────────┐
 │ Write your answer                                                │
 │ Open conversation ▾   Think first ▾                       [Stop] │
 └──────────────────────────────────────────────────────────────────┘
```

Parts, left to right:
- Three dots, 4 px, 5 px apart. One is TEXT_STATUS, two are BORDER_STRONG. The lit one moves one place on when something new has come from the model, at most twice a second. If the model stands still, so do they.
- Step and time, `shell::muted`, 12 px, fixed-width digits if the font has them.
- "Answer now", small ghost button, only after 5 s and only when it can do something. Tooltip: "Stop thinking and answer with what there is".
- Stop stays in the composer where it is today.

Step words (exact):
- Starting…
- Waiting for another answer to be finished…
- Getting the AI ready…   (model is loading)
- Reading…   (the request went to a loaded model, nothing has come back)
- Thinking…
- Writing…
- Trying another line of thought…
- Looking for the weak point…
- Writing it again…
- Starting again…

Time after the step:
- first 5 s: nothing. A quick reply therefore shows only "Writing…".
- then "0:12 of about 30 seconds"; with no expectation "0:12".
- when the time is more than 1.3 times the expectation and at least 10 s over it: "2:40, longer than usual".
- nothing received for 15 s in a thinking or writing step: "Nothing new for 20 seconds. You can wait, or stop it." The number grows in tens. It goes away with the next piece.
- Waiting and Getting ready show only the time passed, never "of about".

After an end (one is new, the rest exist):
- "Stopped." with Continue, Try again (as today)
- "The earlier answer stays." (new: "Answer again" was stopped or failed). It is the page's one-line muted message under the last turn and goes when the next message is sent.
- existing problem sentences with Try again.

Reduced motion (Windows animation effects off): the dots do not move. All three are lit while something came within the last 5 s, dim otherwise.

Screen reader: the line is one element `working`, Role::Status. Its name is the step plus the expectation, for example "Thinking. Usually about a minute." The running clock is not part of the name, so it changes only with the step. The dots have no accessible node. "Answer now" is a normal button in tab order.

SCREEN 2. COMPOSER, HOW LONG THE AI MAY TAKE
A ghost button with a caret beside the mode menu, in place of the "Better answers" switch (`ui/cb-ui-screens/src/dialogue.rs:689` in the talk lane). Its label is the chosen step. Tooltip "How long the AI takes to answer". Accessible name "Time for the answer: Think first, about 30 seconds".

```
  Open conversation ▾   Think first ▾                        [Send]
                      ┌───────────────────────────────────────────┐
                      │   Right away              a few seconds   │
                      │   A direct answer.                        │
                      │ ✓ Think first          about 30 seconds   │
                      │   It thinks before it writes.             │
                      │   Think twice            about a minute   │
                      │   It also looks for the weak point of its │
                      │   own answer and writes it again.         │
                      │   Take your time        about 2 minutes   │
                      │   It tries several lines of thought,      │
                      │   keeps the best and tests it.            │
                      │ ───────────────────────────────────────── │
                      │   Just for the next answer              ▸ │
                      └───────────────────────────────────────────┘
```
- Name in TEXT, time right-aligned in TEXT_MUTED, second line in TEXT_MUTED at 12 px. Menu width 330 px.
- A pick is remembered at once, for this and all other dialogues.
- "Just for the next answer ▸" opens a submenu with the same four names and times, without the second lines. After a pick the button reads "Take your time, once". Picking the remembered step there clears the "once".
- Keyboard: Tab to the button, Enter or Down opens, arrows, Right opens the submenu, Escape closes. It is the same menu component as the mode menu.
- While a reply is being written the menu stays usable and counts for the next answer.
- The start page of a dialogue has the same composer and so the same button.

SCREEN 3. ANSWER AGAIN
In the context menu of the last reply (`dialogue/copy.rs`, `with_menu`) and in the header menu (`dialogue/header.rs`):

```
  Copy
  Copy message
  ─────────────────
  Answer again     ▸   Right away          a few seconds
                       Think first      about 30 seconds
                       Think twice        about a minute
                       Take your time    about 2 minutes
```
In the header menu it stands after "Copy dialogue". It is absent when there is no reply yet, while a reply is being written, when the last turn is the writer's, and when the reply is a mode's ready-made opening line. The old reply goes from the page, the progress line takes its place.

SCREEN 4. THE SAME LINE FOR OTHER SLOW WORK
- Keep what you worked out (`dialogue/keep.rs`): "● · ·  Reading the dialogue… 0:12 of about 20 seconds", with the existing Cancel. Replaces the plain sentence.
- Critical reader (`essay/critic.rs`): "● · ·  Reading "On time"… 0:12", with the existing Stop. The time counts for the section being read.
- The AI begins a mode, or an essay is taken into a dialogue: Screen 1 as it is.
- Here the caller names the step itself. Only Waiting, Getting ready, Starting again and the "Nothing new" sentence replace the caller's words.
- No "Answer now" in either.

STATUS BAR
A reply that took 20 s or longer and ended while its tab was not in front: "The answer in "On heaps" is there." for 8 s, once, in the status bar's ordinary colour. A failed one: "The answer in "On heaps" could not be finished." as a warning. A title over 40 characters is cut with an ellipsis. No sound, no badge.

NOT SHOWN ANYWHERE: model names, tokens, the model's thinking, percentages, a progress bar, number of passes.

# behaviour
PROGRESS
1. The sign of life is a count of pieces received from the model (`signs`). The page never moves the dots on a timer alone.
2. The engine sends `DialogueEvent::Working` when the step changes and, between changes, at most every 500 ms and only if a piece came. A silent model therefore sends nothing. The clock and the "Nothing new" sentence are worked out in the component from its own time, so they go on without events.
3. The page reads the dialogue from the database once when the reply starts and once on TurnFinished. The 250 ms re-reading goes. A safety reading every 5 s stays while busy, for an event that was lost.
4. `WorkingLine` is its own entity with a 1 s timer that runs only while it is shown. gpui redraws the ancestors of a changed child, so the transcript is painted again about twice a second, as often as the blinking caret already causes. It is not read from the database again and its text is not parsed again.
5. Loading: the scheduler reports Started before the model has loaded, so "Getting the AI ready…" holds from Loading until the first piece. Without a Loading event the step is "Reading…" until the first piece.
6. Waiting: Queued is always sent on submit, so "Waiting for another answer…" shows only if Queued is the latest event for more than 700 ms.
7. The clock starts when the message is sent. The comparison with the expected time leaves out waiting and loading.
8. Silence: the existing patience stays (10 minutes to the first piece, 90 s between pieces, then one new try without thinking, shown as "Starting again…"). During loading there is no "Nothing new" sentence.
9. A page opened in the middle of a reply gets the present state from `DialogueView.writing` and goes on from there.

DEPTH
10. The default is Right away. The choice is one for the whole app and is saved at once. If saving fails, the button goes back and the existing settings error line shows.
11. "Once" is used up when a message is sent. If sending fails it comes back with the text. It belongs to the page and is forgotten when the tab closes.
12. Precedence: once, then the remembered choice. Suggested moves and edit-and-resend follow the same rule. Opening a mode uses at most Think first, since the reply is one short question. Continue always goes without thinking: it only finishes a sentence.
13. Time is bounded by two limits. Thinking: the engine watches the stream and ends it after a number of seconds or tokens, whichever is first, and lets the model write from its notes. Passes: a further pass begins only if the work so far plus the pass's expected time fits into the allowance of the step. The first draft always runs. Passes that make sense only together (objection and rewrite) are judged together, first with a thinking rewrite, then with one without. Waiting and loading are not counted.
14. So the time of a step is about the same on every model. How much is done in it varies.
15. A pass that fails, says nothing, or gives unusable JSON is skipped. The best whole draft so far is the reply. The writer is not told.
16. Every whole draft is stored at once as the turn's Complete text and stays hidden until the end, as today.

STOP, HURRY, DELETE, CLOSE
17. Stop before there is a whole draft: as today, "Stopped." with Continue and Try again. Stop after a draft: the draft is the reply, Complete, with no remark.
18. Answer now: during thinking, thinking ends and the reply is written from the notes. With a whole draft, the draft is shown at once. The button then goes. Pressing it as the reply ends does nothing and gives no error.
19. Answer again: the old reply is marked superseded as today. If the new one is stopped or fails before a whole draft, the old one is brought back in one transaction and the page says "The earlier answer stays." Once a new draft is whole, the new one counts. The old one stays in the database and is not reachable on the page.
20. Deleting the dialogue stops its reply (exists). Nothing is brought back into a deleted one.
21. Closing the app: no question is asked. A whole draft is the reply after the next start. Without one: the earlier answer if there was one, else the existing "The reply was cut off before it was finished." with Try again. The writer's message is stored before the model is asked, so it is never at risk.
22. Working in an essay or on another page: the reply goes on in the core and is there on return. Editing is not affected.
23. A message in another dialogue gets its turn between two passes of the long reply and says it is waiting. A running pass is not interrupted.
24. Notes being worked on in the background wait while the deeper model is loaded (exists).
25. Deeper model set but not installed, or too little free memory: the usual model does the work, planned for its speed. Nothing is said about it.
26. AI switched off or Ollama not reachable: the existing messages, unchanged.

SMALL CASES
27. A reply in "It holds" case with no mechanical findings is not rewritten. Think twice is then shorter than usual, which is right.
28. Context too small for thinking in a long dialogue: `ContextBudget` drops older turns as today. If even the latest message does not fit with thinking, the reply is written without it.
29. Expected times change only between replies, never while a line is shown.

# data
Paths are under C:\Users\evanp\Common Book.

TYPES
New `crates/cb-types/src/depth.rs`, exported from lib.rs:
```rust
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Depth { #[default] RightAway, ThinkFirst, ThinkTwice, TakeYourTime }
impl Depth {
    pub const ALL: [Self; 4];
    pub const fn key(self) -> &'static str;    // "right_away" …
    pub const fn label(self) -> &'static str;  // "Right away" …
    pub const fn blurb(self) -> &'static str;  // second line of the menu
}
```
New `crates/cb-types/src/working.rs`:
```rust
pub enum WorkStep { #[default] Starting, WaitingForOther, Loading, Reading, Thinking, Writing,
                    OtherLine, Testing, Rewriting, Again }
pub struct Working {            // Clone, Copy, Default, PartialEq, Eq, serde
    pub step: WorkStep,
    pub elapsed_ms: u32,        // since the message was sent
    pub work_ms: u32,           // the same without waiting and loading; compared with expected_ms
    pub expected_ms: Option<u32>,
    pub signs: u32,             // grows with every piece received
    pub quiet_ms: u32,          // since the last piece
    pub can_hurry: bool,
}
```
`WorkStep::words()` gives the texts. `crates/cb-types/src/dialogue.rs`: `Writing` and `WritingStage` (:110-126) go; `DialogueView.writing: Option<Working>`. `StartDialogue.think_deeper` (:149) and `TurnOptions.think_deeper`, `.deep_model` (:163-171) become `depth: Option<Depth>`; None means as set.

EVENTS (`crates/cb-types/src/events.rs`)
- `DialogueEvent::Working { dialogue: DialogueId, turn: TurnId, now: Working }`
- `CoreEvent::Working { job: JobId, now: Working }` for keeping and the critic
- `Delta` stays as a variant, the engine no longer sends it, the fake still does (`crates/cb-api/tests/fake_dialogue.rs:76` relies on it). `Waiting` is no longer sent by the engine.

SETTINGS (`crates/cb-types/src/settings.rs:466-492`)
`DialogueSettings.depth: Depth` replaces `better_answers`. Read through `#[serde(from = "DialogueSettingsFile")]`, a private struct with all present fields plus `depth: Option<Depth>` and `better_answers: Option<bool>`, `#[serde(default)]`. `depth` wins; else `better_answers == true` gives ThinkTwice (it is what that switch did), false or missing gives RightAway. Only `depth` is written. Saved with `SettingsEdit::set("/dialogue/depth", json!(depth))`. The edit is a JSON pointer, so the first save over an old file must produce a valid file with both keys; a test covers it.

DATABASE
No migration. Meta key `ai.times` through `store.meta()`:
`{"took":{"think_first|qwen3.5:4b":[31200,28800]},"speed":{"qwen3.5:4b":68.0}}`
Keys of `took`: depth, `keep` or `critic`, then `|` and the model. At most 7 times each. The old `dialogue.better_ms` is left alone and no longer read. Damaged JSON counts as empty.
New in `crates/cb-store/src/repo/dialogues.rs`: `pub async fn bring_back(&self, new: TurnId) -> Result<Option<TurnId>>`. In one transaction it finds the turn superseded by `new`, sets it Complete again and marks `new` superseded; None if there is none. `repair_interrupted` (:511) does the same at start for a Streaming turn without text that superseded another.

API (`crates/cb-api/src/api.rs`)
```rust
/// What each depth takes on this PC, in milliseconds. A guess until it has been used a few times.
fn expected_times(&self) -> Pending<Vec<(Depth, u32)>>;
/// Ends the thinking of the reply being written, or gives the draft there is. Nothing to hurry is no error.
fn hurry_turn(&self, id: DialogueId) -> Pending<()>;
fn harvest(&self, id: DialogueId, job: JobId) -> Pending<HarvestResult>;
fn critique_passage(&self, passage: String, base_offset: usize, focus: Option<CritiqueIssue>, job: JobId)
    -> Pending<Vec<CritiqueComment>>;
```
`job` is made by the caller (`JobId::new()`) and returns in `CoreEvent::Working`. `regenerate(id, o)` keeps its signature and takes the depth from `o`.

SCHEDULER (`crates/cb-llm/src`, additive)
```rust
pub fn profile(&self, role: ModelRole) -> Option<ModelProfile>;  // what would really run: name, num_ctx, family
pub async fn structured_watched<T>(&self, .., on: Box<dyn Fn(&GenEvent) + Send + Sync>) -> Result<T, _>;
```
`structured_watched` has the arguments of `structured` plus `on`, through `scheduler/ladder.rs` `attempt`, which today reads events only with a text sink.

ENGINE MODULES (`crates/cb-dialogue/src`)
- `passes.rs`: `Plan::for_(depth, opening, speed) -> Plan`, `Limits`, `async fn run(plan, ask, call, clock, on_draft) -> Outcome`. No store, no scheduler. `on_draft` stores each whole draft.
- `times.rs`: `Times` (load, note, `expected(key, model, plan) -> u32`, speed).
- `progress.rs`: `Tracker` (step, pieces, last piece, pause of the work clock, throttle of events); used by replies, harvest and critic.
- `check.rs`: `findings(said: &[&str], reply: &str, lint: Vec<String>) -> Vec<String>`.
- `reply.rs`: `Call` gets `think: Option<ThinkLimit { ms, tokens }>` in place of the bool; new `Why::ThoughtEnough { notes: String }`.
- `engine.rs`: `Active { turn, stop, hurry: Arc<Notify>, has_draft: bool, tracker }`.

TIMES
Recorded: work time without waiting and loading, only for replies that ran to their end without Stop or Answer now. Expected = median of the recorded times; with fewer than three, the median of them together with the guess. Guess = sum over the planned passes of (typical tokens ÷ speed + 1 s), typical tokens: thinking 1,800 or the limit, reply 220, objection 110, lines 90, comparison 20. Speed = stored value, else the scheduler's `tok_s_ema`, else 30. After every reply: new speed = 0.7 old + 0.3 measured.
Words (`cb_types::working::roughly(ms)`): under 8 s "a few seconds"; to 55 s rounded up to tens, "about 30 seconds"; to 75 s "about a minute"; to 105 s "about a minute and a half"; then "about N minutes".
Guesses with the measured speeds:
| | 4B, 68 tokens/s | 9B, 33.5 tokens/s |
|---|---|---|
| Right away | 4 s | 8 s |
| Think first | 30 s | 50 s |
| Think twice | 60 s | 90 s |
| Take your time | 2 min | 4 min |

UI
New `ui/cb-ui-kit/src/working.rs`: entity `WorkingLine` with `new(cx)`, `named(text)`, `take(Working, cx)`, `clear(cx)`, `on_hurry(handler)`; time from `cx.background_executor().now()` so tests can move the clock. New `ui/cb-ui-screens/src/dialogue/depth.rs`: the menu, "once", "Answer again" and their labels. `DialogueScreen` fields `better: bool` becomes `depth: Depth, once: Option<Depth>, times: Vec<(Depth, u32)>, line: Entity<WorkingLine>`; `times` is loaded when the page opens and after each TurnFinished.

# ai
WHAT OLLAMA ALLOWS
qwen3.5 can only be asked to think or not (`thinking.values` true/false); there are no levels. `num_predict` counts thinking and reply together and cannot limit thinking alone. So thinking is bounded on our side: watch the stream, cancel the call at the limit, then ask again without thinking and hand over the last part of the notes. This works with every model.

THE FOUR STEPS
Right away. One call, no thinking, 1,200 tokens, usual model. As today without the switch.

Think first. One call with thinking, at most 40 s or 3,000 tokens of it, then the reply. Usual model.

Think twice, allowance 120 s. Think first; the draft is stored. Then an objection (no thinking, at most 160 tokens) and the mechanical check. Then a rewrite, thinking at most 30 s or 2,000 tokens. Usual model. "It holds" and no findings: no rewrite.

Take your time, allowance 300 s, the deeper model if one is set up and can load, otherwise the usual one.
- 25 tokens/s or faster: three lines of approach in one sentence each; two drafts, from lines 1 and 2, thinking at most 60 s or 3,000 tokens each; comparison of the two, twice with the order swapped, disagreement keeps the first; objection, thinking at most 45 s or 2,000 tokens; rewrite, thinking at most 60 s or 3,000 tokens; comparison of rewrite and draft, the draft stays if it wins both ways.
- slower: lines; one draft, thinking at most 120 s or 3,000 tokens; objection and rewrite without thinking; no comparison.

WHY THIS IS BETTER, AND NOT ONLY SLOWER
- Thinking before the first sentence: a small model otherwise commits itself to the first stock reply.
- Three lines of different kinds (a distinction, a counterexample, a consequence) break the textbook move. Two drafts from the same prompt tend to be the same draft.
- The objection comes from a fresh conversation in which the model speaks for the author. Asked in the same conversation to improve its text, a small model mostly agrees with itself. A concrete objection brings in something new.
- The comparison is a narrow question with swapped order, against the tendency to prefer the first.
- The check is ordinary code: it cannot be talked round.
- Never longer: every step keeps the word limit of the mode.
This is a reasoned bet, not a measurement. `compare.rs` (step 10) is there to check it blind before anyone relies on the two upper steps.

PROMPTS, new `crates/cb-prompts/src/dialogue/passes.rs`; REVIEW_GUIDE (`dialogue/mod.rs:117`) goes. All guides are added to the last message of the request and never stored.

LINES (JSON, schema {"replies":[string, string, string]}, no thinking, 200 tokens):
"<guide>Before you reply, list three different replies you could give, each in one sentence of at most 25 words. Each must take up the author's exact claim, stay within the mode, and do different work: one draws a distinction the claim needs, one gives a concrete case in which the claim fails or looks strange, one shows something else the author must accept if the claim is true. Put the one that bears hardest on the claim first. Answer with JSON only.</guide>"

LINE: "<guide>Write the reply. Build it on this point and no other: {line} Follow the same rules and word limit as before. Do not mention this note.</guide>"

NOTES, when thinking was ended (last 6,000 characters, cut at a sentence): "<notes>{tail}</notes>\n<guide>These are your private notes so far. Time is up: write the reply now, from the best point in them. Do not mention the notes.</guide>"

OBJECTION, system message of a fresh conversation: "You know the author's position well and defend it as strongly as honesty allows. You read a reply somebody wrote to the author. In at most 80 words, say the strongest thing the author could rightly answer to it, and any claim the reply puts in the author's mouth that the author did not make, with the exact words of the reply. If the reply misses what the author actually said, say what it misses. Judge the reasoning, not the style. If nothing serious can be said against it, answer only: It holds."
User message: "<said>{the author's last message; before it the passage discussed, at most 1,500 characters}</said>\n<reply>{draft}</reply>"

REWRITE, after the draft as the assistant's message: "<guide>The author has not seen the message above. This can be said against it:\n<objection>{objection}</objection>\n{findings, one per line}\nWrite the reply again so that it stands up to this: change the claim, meet the objection in one sentence, or give the point up for a better one. Keep what was right. The same rules, the same language and no longer than before. Write only the reply; do not mention the draft or the objection.</guide>"
After "It holds" the objection block is left out and only the findings stand there.

COMPARE, fresh, greedy, schema {"better":"A"|"B"}: "Two replies to the same message of an author. Which one takes up the author's exact claim, makes a point the author may not have seen, and survives the author's best answer? Length and politeness do not count. Answer with JSON only." Then <said>, <a>, <b>.

CHECK WITHOUT A MODEL
- words in quotation marks, three or more, that occur in none of: the author's messages, the passage discussed, the book text given to the model (compared with folded case, quotes and spaces). Finding: "It quotes words the author did not write: "…"."
- the findings of `lint_reply`: too many questions, missing labels, over length, flattery, closing offers; run on a copy of the state.
A rewrite with more findings than the draft is thrown away.

LIMITS
Every call is TaskKind::DialogueTurn, Priority::Interactive. Sampling as in presets.rs (0.7 without thinking; 1.0, top_p 0.95, presence 1.5 with), JSON calls greedy. num_predict 4,096 with thinking, 1,200 without. The prompt is fitted to the context the model really has (`Scheduler::profile`), not to the one in the settings. Most calls in one reply: 12 (lines 1, two drafts with a handover each 4, comparison 2, objection 1, rewrite with handover 2, comparison 2).
Keeping and the critic ask what they ask today; only their progress is watched, and both also accept the deeper model, so that they need not wait up to two minutes for it to close.
Nothing of lines, notes, objections or comparisons is stored, shown or logged beyond counts and durations.

# steps
- [M] 1. Types. depth.rs and working.rs; depth in TurnOptions and StartDialogue; DialogueSettings.depth with the carry-over from better_answers; the two Working events. Make all crates compile again: ThinkTwice stands for the old 'better' path for now, the switch is bound to RightAway/ThinkTwice. Tests: old settings file with true, false and nothing; first save over an old file; roughly() at its borders.  (crates/cb-types/src/{depth,working,dialogue,settings,events,lib}.rs, crates/cb-api/src/{api.rs,conformance/cases.rs,fake/}, crates/cb-core/src/api.rs, crates/cb-dialogue/src/engine.rs, ui/cb-ui-screens/src/{dialogue,essay}.rs)
- [S] 2. Scheduler. profile(role) and structured_watched. Engine uses profile for the context budget, estimator, sampling family and Turn.model, which also repairs the 8192/16384 mismatch. Tests: profile in single-model mode gives the small model with 8192; a watched structured call reports Thinking and Content.  (crates/cb-llm/src/scheduler.rs, crates/cb-llm/src/scheduler/ladder.rs, crates/cb-llm/tests/it/, crates/cb-dialogue/src/engine.rs)
- [M] 3. Progress end to end. progress.rs (Tracker), engine emits Working and no Delta, the view carries it; the fake goes through the steps with signs; WorkingLine in the kit; the dialogue page shows it and stops polling (5 s safety reading). Tests: throttle, loading held until the first piece, waiting only after 700 ms; line texts for 3 s, 12 s, over the time, silent, reduced motion; label without the clock; the page reads the dialogue twice for one reply.  (crates/cb-dialogue/src/{progress,engine,lib}.rs, crates/cb-api/src/fake/{dialogue,state}.rs, ui/cb-ui-kit/src/{working,lib}.rs, ui/cb-ui-screens/src/dialogue.rs, ui/cb-ui-screens/tests/)
- [S] 4. Keep dialog and critical reader use the line. JobId in harvest and critique_passage, CoreEvent::Working, both accept the deeper model. Tests: the line shows in both; Cancel and Stop still end the work.  (crates/cb-api/src/api.rs, crates/cb-api/src/fake/core_impl.rs, crates/cb-core/src/api.rs, crates/cb-dialogue/src/engine.rs, ui/cb-ui-screens/src/dialogue/keep.rs, ui/cb-ui-screens/src/essay/critic.rs, tests of the three crates)
- [M] 5. Thinking with a limit. ThinkLimit in Call, handover of the notes, hurry_turn and 'Answer now'. Tests with scripted pieces: limit by time and by tokens; the notes reach the next request and nothing of them the reply; hurry while thinking, with a draft, and after the end; Stop during the handover.  (crates/cb-dialogue/src/{reply,engine}.rs, crates/cb-prompts/src/dialogue/passes.rs, crates/cb-api/src/{api.rs,fake/}, crates/cb-core/src/api.rs, ui/cb-ui-kit/src/working.rs, ui/cb-ui-screens/src/dialogue.rs)
- [L] 6. Passes. Prompts and schemas, check.rs, passes.rs with plan, allowance and run; remove review() and REVIEW_GUIDE; bless the golden file again after reading the difference. Tests without a model: plan per depth and speed; a pass that no longer fits is left out; broken JSON, empty objection, 'It holds', a worse rewrite, disagreeing comparisons; every whole draft is stored; openings and Continue are capped.  (crates/cb-prompts/src/dialogue/{passes,mod}.rs, crates/cb-prompts/tests/prompts/golden.rs, crates/cb-dialogue/src/{passes,check,reply,engine,lib}.rs, crates/cb-core/tests/dialogue.rs)
- [S] 7. Learned times. times.rs, meta key ai.times, expected_times, expectation in the progress line. Tests: guess, mixture with fewer than three, median, stopped and hurried replies not counted, damaged JSON.  (crates/cb-dialogue/src/{times,engine}.rs, crates/cb-api/src/{api.rs,fake/}, crates/cb-core/src/api.rs)
- [M] 8. The menu. Composer button, 'Just for the next answer', 'Answer again' in both menus, bring_back in the store and at start; the switch goes. Tests: pick is saved and undone on failure; once is used up, and comes back when sending fails; Answer again stopped early brings the old reply back, also after a restart; keyboard path; start page.  (ui/cb-ui-screens/src/dialogue/{depth,copy,header}.rs, ui/cb-ui-screens/src/dialogue.rs, ui/cb-ui-screens/src/essay.rs, crates/cb-store/src/repo/dialogues.rs, crates/cb-dialogue/src/engine.rs, crates/cb-api/src/fake/dialogue.rs)
- [S] 9. Word from a reply that ended elsewhere. The workspace notes when a reply started, and on TurnFinished tells once if it took 20 s and its tab is not in front. Tests: in front, behind, short, failed, closed tab.  (ui/cb-ui-kit/src/workspace.rs, ui/cb-ui-kit tests)
- [M] 10. Check that it is worth it, and finish. compare.rs writes the four answers to each question in shuffled order as A to D with times, and the key at the end of the file. Prototype states for pictures: every step, over time, silent, menu open, once, Answer again, dark and light. Full test run, then note in TODO.md what the comparison showed; if Take your time does not win, its plan is cut back to Think twice with longer thinking.  (crates/cb-core/examples/compare.rs, ui/cb-ui-screens/examples/prototype.rs, docs/TODO.md)

# shared_files
- crates/cb-types/src/dialogue.rs
- crates/cb-types/src/settings.rs
- crates/cb-types/src/events.rs
- crates/cb-types/src/lib.rs
- crates/cb-api/src/api.rs
- crates/cb-api/src/conformance/cases.rs
- crates/cb-api/src/fake/core_impl.rs
- crates/cb-api/src/fake/dialogue.rs
- crates/cb-api/src/fake/state.rs
- crates/cb-api/tests/fake_dialogue.rs
- crates/cb-api/tests/fake_entries.rs
- crates/cb-core/src/api.rs
- crates/cb-core/examples/compare.rs
- crates/cb-core/tests/dialogue.rs
- crates/cb-dialogue/src/engine.rs
- crates/cb-dialogue/src/reply.rs
- crates/cb-dialogue/src/lib.rs
- crates/cb-llm/src/scheduler.rs
- crates/cb-llm/src/scheduler/ladder.rs
- crates/cb-store/src/repo/dialogues.rs
- crates/cb-prompts/src/dialogue/mod.rs
- crates/cb-prompts/tests/prompts/golden.rs
- ui/cb-ui-kit/src/lib.rs
- ui/cb-ui-kit/src/workspace.rs
- ui/cb-ui-screens/src/dialogue.rs
- ui/cb-ui-screens/src/dialogue/header.rs
- ui/cb-ui-screens/src/dialogue/copy.rs
- ui/cb-ui-screens/src/dialogue/keep.rs
- ui/cb-ui-screens/src/essay.rs
- ui/cb-ui-screens/src/essay/critic.rs
- ui/cb-ui-screens/examples/prototype.rs
- docs/TODO.md

# already_there
Line numbers are of the main tree unless marked (talk), which is the unmerged talk lane at C:\Users\evanp\AppData\Local\Temp\claude\s\868164101209\scratchpad\lanes\talk. They will move with the merge.

- Two stages with a usual time: `Writing`, `WritingStage` crates/cb-types/src/dialogue.rs:110-126; shown by `progress()` and `usually()` (talk) ui/cb-ui-screens/src/dialogue.rs:84, :93. It is plain text with no sign of whether the model is at work, which is the user's complaint.
- The switch: `better_answers` crates/cb-types/src/settings.rs:478 (off by default); (talk) dialogue.rs:362 `set_better`, :689 the Switch.
- Polling: `POLL` 250 ms, (talk) dialogue.rs:62 and :233; reads the whole dialogue each time. The page ignores Delta and Waiting.
- Two passes: `write_reply` (talk) crates/cb-dialogue/src/engine.rs from about :804: thinking draft, stored as Complete, then `reply::review`, stored again. Nothing shows until the turn is let go: `view()` :545 marks it as being written, the page hides it in `render_transcript` :833.
- Median of the last seven times: `BETTER_TIMES` main engine.rs:38, `better_times` / `remember_time` (talk) :867, :876; one list for all models.
- Patience, one new try without thinking, continuation of a cut reply: crates/cb-dialogue/src/reply.rs. Calls are closures, so passes can be tested without a model.
- Thinking with 4,096 tokens: `THINK_NUM_PREDICT` crates/cb-prompts/src/dialogue/presets.rs:10; room kept by `ContextBudget::new` in assemble.rs.
- Deeper model with fallback: `models()` (talk) engine.rs:888; closes after 120 s idle, crates/cb-llm/src/scheduler/deep.rs. It has no setting on screen, only `models.deep` in settings.json, None by default.
- Events Queued, Loading, Started, Restarted, Thinking, Content, Done: crates/cb-llm/src/job.rs. Measured speed: `SchedulerStatus.health[].tok_s_ema`, scheduler.rs.
- `Think::Level` exists in crates/cb-ollama/src/wire.rs:10, but runner.rs:198 always sends true or false.
- Superseding on regenerate: main engine.rs:1000-1029, store dialogues.rs:274; repair at start :511. There is no way back from superseded yet.
- Stop: `stop_turn(DialogueId)`. Cancel of keeping and critic by dropping the Pending: `go_while_wanted` (talk) crates/cb-core/src/api.rs:1245.
- An event that carries a JobId for one caller: `CoreEvent::TransientSources`, cb-core/src/api.rs:579.
- Pattern for the menu: `render_mode_menu` (talk) dialogue.rs:598; submenus: `PopupMenu::submenu`, gpui-component 1.0.0 popup_menu.rs:787. Context menu: `with_menu` in (talk) dialogue/copy.rs.
- Status bar message for 8 s: `tell`, ui/cb-ui-kit/src/workspace.rs:371; TurnFinished arrives there at :364.
- Reduced motion from Windows: `App::reduce_motion()`, gpui 0.3.0 app.rs:1518, set by gpui_kit::init.
- Keep dialog (talk) dialogue/keep.rs:147 with Cancel; critic (talk) essay/critic.rs:102 with Stop.
- Mechanical findings: `lint_reply` crates/cb-dialogue/src/lint.rs. Comparison tool: crates/cb-core/examples/compare.rs.
- Found on the way, repaired in step 2: the engine budgets with the context from the settings (16,384) while fit.rs may run the small model with 8,192.

# risks
- The extra passes may not help. A small model can give a weak objection and spoil a good draft. Guards: "It holds", the check, the comparison in the top step, and the blind comparison in step 10 before the plans are final. In Think twice nothing but the check protects the draft.
- Handing cut-off thinking over as notes is untried. If replies mention notes or become worse, hand nothing over and write without thinking.
- Small context: with 8,192 and 4,096 kept for thinking, about 3,400 tokens remain for the prompt. Long dialogues lose older turns sooner in the upper three steps than in Right away.
- The deeper model would run at perhaps 10 tokens/s on an 8 GB card. Take your time then has one draft and a rewrite without thinking, and may be no better than the usual model with all passes. Compare both.
- A pass of up to 60 s (120 s with a slow model) holds up a quick reply in another dialogue. The page says so, but it can annoy.
- Signature changes in harvest, critique_passage, TurnOptions and StartDialogue touch code of the talk lane. Start only after the merge, and do step 1 in one go.
- Tests and pictures that relied on the 250 ms reading need the events or the 5 s reading. The fake must send TurnFinished reliably.
- Event channels are unbounded; the throttle is what keeps them small. It belongs in the Tracker, not in the page.
- A guess shown as a time can be wrong at first. After three answers of a step it is learned; until then "about" is a rough word.
- Bringing back an earlier reply writes to stored dialogues. One transaction, with tests for a restart in the middle.

# left_out
- Showing the model's thinking, or the draft before it is tested. The user wants the reply complete.
- A slider or free number of minutes. Four named steps say what is done; a number would promise precision there is not.
- A depth per dialogue or per mode. One remembered choice and "once" cover it.
- Leafing between the earlier and the new answer. The earlier ones stay in the database, so it can come later.
- The author's notes as additional material for the upper steps. Probably the next real gain, but a design of its own (which notes, how quoted); `BookContext` is the place for it and is empty today.
- A setting on screen for the deeper model.
- Interrupting a long answer for a quick one.
- Windows notifications and sounds.
- Spoken announcements. gpui has no live regions; the line can be read when the reader goes to it.
- Going on with an unfinished deep answer after a restart.
- Steps of depth for keeping, the critic, notes and suggested reading. They get only the progress line.
- Wiring for lessons from books. The learning tool can use the same options and the same line, since both hang on dialogues.

# not_verified
Nothing was built, run or tested; all this is from reading.
- Whether any pass makes the replies better. My reasons come from general knowledge of small models and from memory of the literature on self-correction, not from a test here.
- Speed and quality of qwen3:14b on this PC. It is not in docs/research/model_benchmark.md; about 10 tokens/s is my estimate.
- That the installed Ollama reports only true and false as thinking values for qwen3.5. I saw it in the code's test data, not on the machine.
- How long qwen3.5 really thinks on such questions. The 1,800 tokens, and so the guessed times and the table, are assumptions on top of measured speeds.
- Which model and settings the user has in use. I did not read the app's data.
- Whether tests in cb-core or the conformance cases wait for Delta events from the engine. I found only crates/cb-api/tests/fake_dialogue.rs:76.
- The fake Ollama of the test kit has Delay only before a reply, not between pieces. Limits by time and the silence sentence are therefore tested on closures in passes.rs and reply.rs; an end-to-end test would need a small addition to crates/cb-testkit/src/ollama.rs.
- Whether a popup menu item can hold two lines and a right-aligned time with the stock component. If not, use its element item; if that fails too, put the second line into a tooltip.
- That a redraw twice a second is unnoticeable in a very long dialogue. The caret already causes it, but I did not measure.
- The line numbers after the five lanes are merged. The lanes were still being written when I read them.
