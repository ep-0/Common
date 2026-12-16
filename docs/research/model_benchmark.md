# Local model benchmark (measured 2026-12-15 on this PC)

Hardware: i7-14700F, 32 GB RAM, RTX 4060 Ti 8 GB, Windows 11, Ollama 0.40.14 (tray server on 127.0.0.1:11434).
All runs: `think: false`, non-streaming `/api/chat`, 400-token generations, median of 3 runs.
Script: `bench_models.py` (kept in the session scratchpad; numbers reproduced here).

| Model / options | size (ps) | on GPU | decode tok/s | prefill tok/s | cold load | free RAM while loaded | JSON-schema output |
|---|---|---|---|---|---|---|---|
| qwen3.5:4b, num_ctx 8192 | 3.36 GB | 100 % | 69–71 | 4,537 | 8.4 s | 18.5 GB | valid |
| qwen3.5:9b, num_ctx 8192 | 6.39 GB | 87.7 % | 39.6 | 2,758 | 9.1 s | 20.0 GB | valid |
| qwen3.5:9b, num_ctx 12288 | 6.52 GB | 85.6 % | 36.9 | 2,542 | 6.1 s | 19.9 GB | valid |
| qwen3.5:9b, num_ctx 16384 | 6.69 GB | 83.7 % | 33.5 | 2,321 | 9.8 s | 18.3 GB | valid |
| qwen3.6:35b-a3b, num_ctx 8192, defaults | — | — | **load fails: HTTP 500** | — | — | — | — |
| qwen3.6:35b-a3b, num_ctx 8192, `draft_num_predict: 0` | 22.0 GB | 25.6 % | 26–41 (warms up) | 413 | 33.1 s | **4.7 GB** | valid |
| qwen3.6:35b-a3b, num_ctx 16384, `draft_num_predict: 0` | 22.2 GB | 25.3 % | 27–42 | 415 | 32.5 s | **4.2 GB** | valid |

Notes
- qwen3.5:9b never goes fully onto the GPU here (~5.6 GB VRAM cap; the rest, likely the vision projector/output layer, runs on CPU) but stays fast. VRAM in use with it loaded: ~7.4 GB of 8 GB.
- qwen3.6:35b-a3b **requires** `options.draft_num_predict = 0` (its default MTP draft setting fails to load on 8 GB). Prefill is ~6x slower than the 9B, so a 4k-token dialogue history costs ~10 s before the first token. It leaves only ~4 GB RAM free: unsafe while games/browsers run.
- Quality (same prompts): all three produced faithful rephrasings and valid JSON. The 35B's Socratic questions were noticeably sharper; the 4B mislabeled a self-written note with attribution "User-generated note" (needs prompt guard: attribution null unless a quote).
- Background JSON jobs: 9B ~3.8–4.6 s wall, 4B ~2.8 s wall (short notes).

## Decision
- **Primary (default for everything): `qwen3.5:9b`**, `num_ctx` 16384 for dialogue (33 tok/s) — one num_ctx app-wide per model to avoid reloads. Newest Qwen generation that runs fully interactive on this PC.
- **Fast (optional):** `qwen3.5:4b` (installed) for background jobs only when the 9B is not resident, or CPU-pinned (`num_gpu: 0`).
- **Deep (opt-in, off by default): `qwen3.6:35b-a3b`** with `draft_num_predict: 0`, `num_ctx` 8192, dialogue only; gate on ≥ 12 GB free RAM before loading; warn about 30 s load and slower first token.
- Not used: `qwen4:35b-a3b` (37 GB, needs Ollama ≥ 0.40.21, ~80 % would sit in RAM), `qwen3.8:27b` (dense, ~3–4 tok/s here), `qwen3:14b` (obsolete; user may delete to free 9.3 GB).
