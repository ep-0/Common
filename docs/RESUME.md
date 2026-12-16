# Common Book — where the build stopped (2026-12-16)

Everything below is saved on disk. Nothing is committed to git yet (the repo was initialised for tracking only).
All workflow progress is journaled: resuming re-uses every finished agent and only re-runs unfinished ones.

## Done
- Research, model benchmark (qwen3.5:9b primary at num_ctx 16384; qwen3.5:4b fast; qwen3.6:35b-a3b opt-in Deep with `draft_num_predict: 0`): `docs/research/`.
- Architecture: `docs/DESIGN.md` (v1.2; v1.3 fold-in partly written by the UI planner, see below).
- UI: nine user-approved Studio mockups (`docs/mockups/project/Studio-*.dc.html`, canvas https://claude.ai/artifact/Uha42GzWksrpXNVfiS6yH2), spec `docs/design/studio-ui.md`, tokens/theme JSON, API gaps `docs/design/studio-api-gaps.md`.
  Decisions: Studio dark; declutter; originals only via ⋯ → Version history; WYSIWYG + toolbar + paragraph styles; Title = `#`, H1–H3 = `##`–`####`; Ctrl+K link, Ctrl+P palette.
- WYSIWYG editor design (reviewed, revision 2): `docs/design/richtext-editor.md`; tested prototype copied to `docs/research/probes/richtext-probe`.
- Side research: fonts (`docs/research/fonts`), Ollama 0.40.14→0.40.22 delta, live scholarly API samples (`docs/research/api-samples`, note the Wikiquote/OpenAlex/IEP mismatches), dependency audit (docx-rs pulls zip 8.6.0 with 8 RustSec advisories — resolve before release), app icon (`docs/design/brand`).
- Non-UI workspace (root `Cargo.toml`, `crates/*`, `xtask`, `tools/cb-eval`): scaffold + frozen interfaces (`docs/contracts.md`); implemented, reviewed and fixed: cb-types, cb-text, cb-settings, cb-testkit, cb-spell, cb-api (+FakeCore), xtask, cb-faithful, cb-rank, cb-docs, cb-ollama, cb-store, cb-scholar (core part). Implemented + reviewed, fix pending: cb-ollama-host, cb-prompts, cb-scholar (sources). Implemented, review pending: cb-llm.
- UI plan: `docs/design/ui-plan.md` and `docs/design/contract-delta-v1.3.md` written by the planner (NOT yet reviewed).

## Not done (in order)
1. Core build, remaining: fix ollama-host, prompts, scholar-sources; review+fix llm; implement/review/fix semantic, dialogue, eval, enrich, core; final workspace verify.
   Resume: Workflow `{scriptPath: "C:\Users\evanp\.claude\projects\C--Users-evanp-Common-Book\21d39221-288c-4b6b-8419-a34c3999580c\workflows\scripts\common-book-core-build-wf_b1802c4d-633.js", resumeFromRunId: "wf_b1802c4d-633"}`
2. UI wave A (plan review → staging `ui/` workspace scaffold → rich-text engine, toolbar, theme/fonts, shell units, each reviewed and fixed).
   Resume: Workflow `{scriptPath: "C:\Users\evanp\.claude\projects\C--Users-evanp-Common-Book\21d39221-288c-4b6b-8419-a34c3999580c\workflows\scripts\ui-wave-a-wf_64ebe645-09e.js", resumeFromRunId: "wf_64ebe645-09e"}`
   (The `ui/` staging workspace has not been created yet.)
3. Apply `contract-delta-v1.3.md`, merge `ui/` into the root workspace (move `ui/cb-richtext` → `crates/cb-richtext`), UI wave B (screens, app binary), whole-workspace adversarial review, end-to-end run (Ollama started only if needed; only what the app started is stopped/unloaded).
4. Optional short tasks that were paused (journal `wf_322f7ae8-a71`, script `...\workflows\scripts\side-quests-wf_322f7ae8-a71.js`): CF_HTML codec, paste converter choice, Markdown edge-case corpus (partial files in `docs/research/richtext-corpus`), capture corpus (partial in `docs/research/capture-corpus`), icon check.

## Notes
- Build from PowerShell (Git Bash's `link` shadows MSVC), Rust 1.100.1 (pinned), target pools `target\p0..p3` (core) and `target\ui0..ui1` (UI).
- Scratchpad files (screenshots, shot.ps1) may be cleared by Windows; durable copies of probes are under `docs/research/probes`.
- The Ollama tray app was started once by an early `ollama list` during research; close it from the tray if you do not want it running.
- `.cargo/config.toml` has a placeholder `CB_PROJECT_URL` to replace before release.
