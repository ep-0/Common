# Ollama 0.40.14 -> 0.40.22 delta, as it affects DESIGN.md §7

Date: 2026-12-16. Installed: 0.40.14. Latest stable: **v0.40.22** (5 Dec). Newest tag: **v0.40.23-rc0** (14 Dec, pre-release).
DESIGN.md was not edited. Each item below says what changed, where it comes from, and what it means for §7 (and §4.5/§8.8 where relevant).

**Method.** The release notes v0.40.15 to v0.40.23-rc0 were read on github.com/ollama/ollama/releases. The commit list (149 commits) came from the GitHub compare API. At tags `v0.40.14` and `v0.40.22` I downloaded these source files and diffed them: `envconfig/config.go`, `api/types.go`, `docs/api.md`, `docs/faq.mdx`, `docs/windows.mdx`, `server/sched.go`, `server/routes.go`, `types/model/thinking.go`, `model/renderers/thinking.go`, `model/parsers/qwen35.go`, `llm/llama_server.go`, `llm/server.go`, `app/ollama.iss`, `app/server/server.go`, `app/server/server_windows.go`, `app/cmd/app/app_windows.go`, `app/store/store.go` and `app/store/database.go`. Statements marked *(code)* were checked in that source. Statements marked *(notes)* come only from release notes. Nothing was run against the local Ollama.

## Summary for §7

| Area | Changed? | Impact on §7 |
|---|---|---|
| `/api/chat` `think` | Yes (0.40.17, 0.40.22) | Small: `think:false` turns into the lowest thinking level when a model's `thinking.values` lacks `false`. Add one check (D1). |
| `/api/chat` `format` | Internal only | None for qwen3.5 or qwen3.6 (D2) |
| Stream termination | Yes (Go client, rc0 server) | None. "EOF without done = Incomplete" already matches (D3). |
| keep_alive / unload / reload | Reload reasons are logged; a change of `shift` no longer reloads | None. The §7.4 invariant is still needed. Useful for diagnosis (D4). |
| `/api/ps` fields | **No change** (struct identical) | None (D5) |
| `/api/show` | New `serving_context_length` and `licenses` | Optional use (D5) |
| `draft_num_predict` | No change on the llama.cpp path | None. Deep still needs `draft_num_predict: 0` (D6). |
| qwen3.5 / qwen3.6 / qwen4 | qwen3.5 now allows parallel slots. YaRN is MLX only. Qwen4 has thinking levels. | One parallelism caveat for EXTERNAL servers (D7, D8) |
| `OLLAMA_NUM_PARALLEL` | Default changed from 1 to 0 ("backend default"). llama.cpp still uses 1. | Keep setting 1 explicitly on our spawn (D8) |
| Tray app (Windows) | **No change** (files identical) | None from the update. A related local finding: WMIC is missing, so reapServers does nothing (D9). |
| Windows installer | `ollama.iss` identical. A new **preview channel**. | Parse `-rc` in the version (D10) |
| New `OLLAMA_*` variables | 4 MLX-only KV-cache variables. `OLLAMA_NOPRUNE` has wider scope. | None on Windows/llama.cpp (D11) |
| Embedding API | `EmbedRequest` identical | None (D12) |
| qwen3-embedding:0.6b | Confirmed: 1024 dims, 32768 context, 639 MB, Q8_0 | Matches §4.3/§8.8 (D13) |

---

## D1. `think` handling: explicit off can become a level *(code + notes)*

- **0.40.17, commit 563261918, "Map disabled thinking to the models lowest supported level" (#19684).** In `model/renderers/thinking.go`, `ResolveThinking` now returns `thinking.Values[0]` (the lowest level) when the request is `think:false` and the model's descriptor does not support `false`. Before, a `false` the model could not honour was passed through. `server/routes.go` applies this to Harmony (gpt-oss) models in both `GenerateHandler` and `ChatHandler`. `docs/capabilities/thinking.mdx` now says: "`false`: request no thinking output. Models that cannot disable thinking use their lowest supported level instead."
- **0.40.22, #20178 and #20185 (Qwen4 effort levels and "off"), plus #20186 (CLI levels).** `types/model/thinking.go` has a new `Thinking.Disabled []string`: a model's own names for "off". `ResolveThinking` maps those names to `false`. Release note: "Qwen4 offers off, low, high, and xhigh".
- **qwen3.5 and qwen3.6:** their descriptors are boolean (DESIGN §7.2 says so). If `false` is among the values, `think:false` behaves exactly as before. I did not open the qwen3.5 renderer's descriptor to confirm that `false` is listed. That is assumed from DESIGN and the 0.40.14 benchmark.
- **Impact on §7.2:** the rule "cb-llm sends only listed values; `think:false` for every JSON task" is still right. **Add:** a model is eligible for a JSON-task role only if `/api/show` `thinking.values` contains `false` (or the model lacks the thinking capability). Otherwise, from 0.40.17 on, `think:false` silently produces thinking tokens before the JSON. That costs latency and `num_predict`. Suggest a conformance case in cb-llm or the advisor.

## D2. `format` (structured output) *(code)*

- `server/routes.go` adds `prepareStructuredOutput(...)`. It passes `FormatFrames` to the runner only when the model's builtin parser implements `StructuredOutputFrames`. `model/parsers/qwen35.go` at v0.40.22 does **not** implement it. So the way qwen3.5 combines `format` with `ThinkingClose` is unchanged.
- The `ChatRequest` struct is identical between the tags (a hash of the struct block matched).
- The qwen35 parser has one change: a `closedThinkPrefill` flag for renderers that close the think block on prefill. It came with the MiMo V2.6 renderer for Qwen3.5 (#19400). It does not affect our requests, which never prefill an assistant turn (an assumption about our own prompts).
- **Impact on §7:** none.

## D3. Stream termination and errors *(code + notes)*

- #20109 "api: report incomplete chat and generate streams" changes the Go **client** only: `streamGeneration` returns `io.ErrUnexpectedEOF` when a streamed generation ends without `done`. #20108 does the same for the desktop app.
- `0af46ed42` "server: ignore completion chunks after a parser error". On the server, after a parser error no further chunks are emitted.
- **0.40.23-rc0** #20107 "Surfaced failed llama-server streams" *(notes only)*: the server will report a failed runner stream instead of ending quietly.
- **Impact:** §4.5 already says "EOF without done = Err(Incomplete)" and "mid-stream {"error"} = Err(StreamError)". That matches upstream's direction, so nothing changes. In 0.40.23 more failures should arrive as `{"error"}` lines instead of a bare EOF. Both paths are already tested (§13 ollama row).

## D4. keep_alive, unload and reload semantics *(code)*

- `keep_alive` fields on chat, generate and embed requests are unchanged. The `OLLAMA_KEEP_ALIVE` default is still 5m.
- `server/sched.go`: `needsReload` became `reloadReason`. A reload now logs at **INFO**: `reloading model reason=<...>`. The reasons are "runner options changed", "adapters changed", "projectors changed", "no model loaded", "runner did not respond: ..." and "request needs context shift, which the loaded runner was launched without".
- **0.40.17 (#19748)** "Changing context shift no longer reloads the model". Runners always launch with context shift if the model can use it, and `shift:false` is enforced per request.
- A change in options still reloads (`!reflect.DeepEqual(optsExisting, optsNew)` on non-MLX). **The §7.4 invariant (identical load options between unloads) is still required.**
- During shutdown, runner `Close()` calls now run outside `loadedMu`. While one model unloads, requests for other loaded models are no longer blocked. This helps the "unload Primary, keep CPU lanes running" paths a little.
- **Impact on §7.4:** none to the rules. *Suggestion:* the invariant and soak tests, and the "Unreachable: show log tail" path, can grep `ollama-serve.log` for `reloading model` on an Owned server and flag any unexpected reload with its reason. This needs 0.40.17 or later. On 0.40.14 the message is only at debug level.

## D5. `/api/ps` and `/api/show` fields *(code)*

- `ProcessModelResponse` is **identical** at both tags. Its fields are `name`, `model`, `size`, `digest`, `details`, `expires_at`, `size_vram`, `context_length` and `runner` (omitempty). There is still no `num_gpu` and no `num_thread`, so the §7.4 "Foreign" reasoning stands.
- `ShowResponse` gains two fields:
  - `serving_context_length`: "the per-request local context limit when an explicit configuration makes it known without loading the model. Zero means unknown". In practice it is set when `OLLAMA_CONTEXT_LENGTH` or a Modelfile `num_ctx` applies.
  - `licenses []string`. `license` is deprecated but still returned.
- **Impact:** none required. cb-ollama's `ShowResponse` must tolerate unknown fields (serde ignores them by default; deny_unknown_fields must not be used). *Optional:* in EXTERNAL mode, report `serving_context_length` beside the server's settings.

## D6. Draft / speculative decoding (`draft_num_predict`) *(code)*

- `api.Options.DraftNumPredict` (json `draft_num_predict`) still defaults to **4** at both tags. Every line mentioning drafts in `llm/llama_server.go` and `llm/server.go` is identical.
- All drafting work in the range is on MLX (Apple and Linux CUDA): #19663 batched speculative verification, #19769 batched drafting, #20296 DFlash2, #20344. Windows uses the llama.cpp path, which these do not touch.
- **Caveat (added by checker):** the v0.40.22 release notes say "updated MLX and llama.cpp" (under Windows CUDA, alongside B300/sm103 support). The Go wrapper code above is identical, but the bundled llama.cpp/llama-server itself changed and was not diffed. Its draft handling and memory use could differ, which is a further reason to recalibrate after updating.
- **Impact on §7.3:** none. Deep (qwen3.6:35b-a3b) keeps `draft_num_predict: 0` in its `LoadOptions`. Not re-verified: whether the qwen3.6 load still fails without it on 0.40.22, because I did not load any model.

## D7. Qwen model support *(code + notes)*

- **qwen3.5 / qwen35moe / qwen3next:** **84dc81db1 (#19545, 0.40.15)** removed these from the list of architectures forced to `num_parallel=1`, together with mllama, qwen3vl, lfm2 and nemotron_h. The commit message says llama-server supports several slots for recurrent models. See D8 for the impact.
- **"Qwen3 and Qwen3.5 support long-context YaRN scaling" (0.40.15)** is **MLX only**: commit cdd4b55b4 is titled "mlx: support YaRN scaling in Qwen3 and Qwen3.5 (#19231)". It does not apply to the Windows GGUF path. No §7 impact.
- **qwen3.6:** no commit in the range names it.
- **Qwen4:** "Featured Qwen4-35B-A3B" (0.40.21). Its thinking levels are off, low, high and xhigh (D1). MLX kernels for it were added in rc0. Its size is not changed by anything here, so §7.2 still holds: never offered for a role, "too large for this PC".
- **Qwen3.8 Flash Next:** "uses about 27 GiB less memory on Apple silicon" (0.40.16). That is Apple only. §7.3's "qwen3.8:27b too slow here" verdict is unaffected (a different model and a different runner).
- **MiMo V2.6 (9B)** uses the Qwen3.5 renderer (#19400). It is not a Qwen family model, so the advisor's Qwen-only listing ignores it.

## D8. Parallelism: `OLLAMA_NUM_PARALLEL` default and qwen3.5 slots *(code)*

- `envconfig`: `NumParallel = Uint("OLLAMA_NUM_PARALLEL", 1)` became `Uint("OLLAMA_NUM_PARALLEL", 0)`, described as "(0 selects the backend default)". The scheduler still computes `numParallel := max(int(envconfig.NumParallel()), 1)`, so on llama.cpp an unset variable still means **1**. `docs/faq.mdx` agrees: only "MLX on Metal" chooses a memory-based default; "other backends default to 1".
- Embedding (non-completion) models on llama.cpp are still forced to 1.
- **What changed for us:** on 0.40.14, a tray server with a user-set `OLLAMA_NUM_PARALLEL=4` still ran qwen3.5 with 1 slot (and logged a warning). On 0.40.15 and later it gets 4 slots. KV and recurrent-state memory grows with the slot count, so the 9B's `size` rises and its `vram_ratio` falls at the same `num_ctx`.
- **Impact on §7.1, §7.3 and §7.4:**
  - Owned spawn: keep `OLLAMA_NUM_PARALLEL=1` (DESIGN already sets it). No change.
  - EXTERNAL: a calibration baseline taken under one server configuration can be wrong under another. Spill detection is relative to the baseline, so a lower ratio from the start counts as the baseline, not a spill. Suggest: record `/api/ps` `size` for the Primary at the chosen `num_ctx` in `CalibrationResult`. If a later load of our Primary at the same `num_ctx` and options reports a `size` more than about 5% larger, show the existing **Recalibrate** notice with the reason "Ollama's settings changed". This is a cheap check and catches `NUM_PARALLEL`, KV type and flash-attention changes alike.
  - `allow_evict_foreign` and the "server capacity 3" logic are unaffected: the `OLLAMA_MAX_LOADED_MODELS` default is still 0, which means 3 per GPU.

## D9. Tray app behaviour on Windows *(code; one local check)*

- These files are **byte-identical** between v0.40.14 and v0.40.22: `app/server/server.go`, `app/server/server_windows.go` (`reapServers`), `app/cmd/app/app_windows.go`, `app/store/store.go` and `app/store/database.go` (so the `db.sqlite` custom models folder setting is unchanged). Auto-start, the restart loop and reaping are unchanged. The app changes in the range are for macOS (#20015 menu bar), the chat UI (#20090) and interrupted-stream reporting (#20108).
- **Local finding (not a delta, but it changes §7.1 on this PC).** The tray's `reapServers` runs `wmic process where name='ollama.exe' get ProcessId`. If that command fails, the function returns `nil` (it logs "no ollama processes found"). On this PC **`C:\Windows\System32\wbem\WMIC.exe` does not exist** (checked with Test-Path; WMIC is an optional feature on recent Windows 11).
  - So when the tray starts while our Owned server holds the port, its `ollama serve` exits with code 1. It calls `reapServers()` once, which **does nothing** but returns nil, so the tray takes the "conflicting server stopped" branch and keeps retrying every `restartDelay`.
  - Our server is **not** killed. The tray's server binds as soon as ours exits, for example at our quit.
  - **Impact on §7.1:** the "unexpected child exit (the tray's reapServers)" branch is unlikely on this PC but must stay, because WMIC can be installed. After our quit the tray takes over the port, and that is harmless. A respawn of ours after a crash could race the tray's retry loop. That case is covered by "our child exited and something answers -> External".
  - Not verified: the `restartDelay` value. I did not run the tray.

## D10. Windows installer and paths *(code + docs)*

- `app/ollama.iss` is **byte-identical**: `AppId={{44E83376-CE68-45EB-8FC1-393500EB558C}`, `DefaultDirName={localappdata}\Programs\Ollama`, the startup shortcut `{userstartup}\Ollama.lnk`, and the data folder `%LOCALAPPDATA%\Ollama` (with `ollama.pid`, `server.log` and `updates`). DESIGN §7.1's exe lookup (`%LOCALAPPDATA%\Programs\Ollama\ollama.exe`, then the Uninstall key `{44E83376-...}_is1`, then PATH) is still right.
- **New: a preview channel (#19801, in 0.40.17 or later).** `docs/faq.mdx` documents `OllamaSetup.exe?channel=preview` and `$env:OLLAMA_CHANNEL="preview"; irm https://ollama.com/install.ps1?channel=preview | iex`.
- **Impact on §7.2:** users can now easily end up on `0.40.23-rc0`. The version gate should parse the semver pre-release suffix from `/api/version` (`"0.40.23-rc0"`). It should treat any `-rc` build as "pre-release" in the hint ("Ollama 0.40.23-rc0 is a pre-release; Common Book is tested with 0.40.22"), not compare it as newer than 0.40.22. The "Installer check: OllamaSetup.exe running?" step needs no change, because the file name is the same.

## D11. `OLLAMA_*` environment variables *(code)*

| Variable | 0.40.14 | 0.40.22 | Matters on this PC? |
|---|---|---|---|
| `OLLAMA_NUM_PARALLEL` | default 1, "Maximum number of parallel requests" | default 0, "(0 selects the backend default)" | See D8 |
| `OLLAMA_NOPRUNE` | "Do not prune model blobs on startup" | "Skip automatic model-blob and KV-cache cleanup" | No (the KV part is MLX) |
| `OLLAMA_KV_CACHE_DIR` | (none) | MLX conversation cache directory | No (MLX) |
| `OLLAMA_KV_CACHE_DISK_SIZE` | (none) | MLX disk cache limit, default 10%, `0` disables | No (MLX) |
| `OLLAMA_KV_CACHE_DISK_TTL` | (none) | default 24h | No (MLX) |
| `OLLAMA_KV_CACHE_POLICY` | (none) | balanced / lean / warm | No (MLX) |

Unchanged: `OLLAMA_HOST`, `OLLAMA_MODELS`, `OLLAMA_NO_CLOUD`, `OLLAMA_MAX_LOADED_MODELS`, `OLLAMA_FLASH_ATTENTION`, `OLLAMA_KV_CACHE_TYPE`, `OLLAMA_KEEP_ALIVE`, `OLLAMA_CONTEXT_LENGTH`, `OLLAMA_LOAD_TIMEOUT`, `OLLAMA_MAX_QUEUE` and `LLAMA_ARG_FIT`. **Impact on §7.1:** the owned spawn environment needs no change. Do not set the new MLX variables. They are harmless on Windows but meaningless there.

## D12. Embedding API *(code)*

- `EmbedRequest` is identical: `model`, `input`, `keep_alive`, `truncate`, `dimensions` ("truncates the output embedding to the specified dimension") and `options`. `/api/embed` in `docs/api.md` is unchanged.
- The only embedding change is #20157, the EmbeddingGemma 2 image budget. It is irrelevant to us.
- Non-completion models on llama.cpp are still loaded with 1 slot (D8).
- **Impact:** none.

## D13. qwen3-embedding:0.6b in the Ollama library *(verified on ollama.com)*

| Property | Value | Source |
|---|---|---|
| Download size | **639 MB** (model layer 639,150,592 bytes) | tags page; registry manifest `registry.ollama.ai/v2/library/qwen3-embedding/manifests/0.6b` |
| Digest | `ac6da0dfba84` (model blob `sha256:06507c7b4268...`) | tags page, manifest |
| Quantization | Q8_0 (`0.6b` = `0.6b-q8_0`; `0.6b-fp16` is 1.2 GB) | tags page |
| Parameters | 596M | library page |
| Context | **32K**; GGUF `qwen3.context_length = 32768` | tags page; blob metadata page |
| Embedding dimension | **1024**; GGUF `qwen3.embedding_length = 1024` | blob metadata page |
| Layers / pooling | 28 blocks, pooling `last` | blob metadata page |
| MRL | output dimensions **32 to 1024** | Hugging Face card Qwen/Qwen3-Embedding-0.6B |
| Instructions | Queries should be prefixed `Instruct: {task}\nQuery:{query}`; documents get no prefix | HF card |

**Impact:** DESIGN's `dims 512 (MRL), fallback 1024 (native)` and "639 MB" are correct. `num_ctx 2048` is well within 32768. The HF card says the query instruction improves retrieval. I did not check whether §8.8 applies the `Instruct:` prefix to suggestion and related-entry queries (open question).

---

## Sources

- Releases: https://github.com/ollama/ollama/releases (v0.40.15 to v0.40.23-rc0); individual pages at `https://github.com/ollama/ollama/releases/tag/v0.40.{15,17,22}` and `.../v0.40.23-rc0`
- Compare (commit list): https://api.github.com/repos/ollama/ollama/compare/v0.40.14...v0.40.22
- Commits: https://github.com/ollama/ollama/commit/563261918 (#19684 think), https://github.com/ollama/ollama/commit/84dc81db1 (#19545 parallel), #19748 (shift no reload), #19801 (preview channel), #20109/#20108 (incomplete streams), #20178/#20185 (Qwen4 levels), #19231 (MLX YaRN)
- Source at tags: `https://raw.githubusercontent.com/ollama/ollama/<tag>/{envconfig/config.go, api/types.go, server/sched.go, server/routes.go, types/model/thinking.go, model/renderers/thinking.go, model/parsers/qwen35.go, llm/llama_server.go, llm/server.go, app/ollama.iss, app/server/server.go, app/server/server_windows.go, app/cmd/app/app_windows.go, app/store/*.go, docs/faq.mdx, docs/api.md}`
- Model: https://ollama.com/library/qwen3-embedding/tags, https://ollama.com/library/qwen3-embedding:0.6b/blobs/06507c7b4268, https://huggingface.co/Qwen/Qwen3-Embedding-0.6B

## Verified vs. assumed

- **Verified in source (both tags):** D1 code paths, D2 (qwen35 parser has no `StructuredOutputFrames`), D4, D5 structs, D6 draft lines, D8 env default and scheduler, D9 tray files identical, D10 `.iss` identical, D11 env table, D12 `EmbedRequest`.
- **Verified locally:** WMIC.exe is absent on this PC.
- **Verified on ollama.com and HF:** every D13 figure.
- **From release notes only:** the rc0 items (#20107 server stream failures), "Featured Qwen4-35B-A3B", and the Apple-only memory claims.
- **Assumed:**
  - qwen3.5 and qwen3.6 `thinking.values` include `false` (from DESIGN; not re-read from their renderers).
  - Deep still needs `draft_num_predict: 0` on 0.40.22.
  - The compare API listed only 300 of 683 changed files. Areas outside the files diffed above (for example `discover/` GPU memory accounting on Windows) were not read line by line.
