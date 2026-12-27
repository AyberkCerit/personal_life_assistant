# M0 results (draft, 2026-12-09)

Spec §18 M0 exit criteria (a)–(f), plan Task 0.8. Editor trial (f) done on 2026-12-09 with Samsung Keyboard; the go/no-go decision was the owner's (below).

## Phone

Samsung Galaxy S25 FE (SM-S731B), Exynos 2400 (`s5e9945`, 10 cores), 8 GB (7.0 GiB visible), Android 17 / API 37.
CPU features include `asimddp`, `i8mm`, `sve2`. GPU is Xclipse (AMD), not Adreno, so the OpenCL variant does not apply.
Raw: `results/device.txt`.

## Speed (`llama-bench`, CPU, flash attention, KV q8_0)

| Model | Threads | pp512 tk/s | tg128 tk/s | Peak RSS |
|---|---|---|---|---|
| Q3_K_M (desktop model) | 2 / 4 / 6 | 7.6 / 10.9 / 16.6 | 5.2 / 7.6 / 9.2 | 2.4–2.6 GB |
| **Q4_0** | 2 / 4 / 6 | 25.8 / 40.4 / **54.7** | 10.1 / 9.6 / **9.8** | 2.8–3.3 GB |
| Q4_K_M | 2 / 4 / 6 | 9.9 / 14.4 / 16.7 | 7.0 / 8.1 / 9.8 | 2.9–3.1 GB |

Q4_0 is repacked for i8mm/KleidiAI; Q3_K is not, and Q4_K on this build gets no KleidiAI kernel.
Generation is memory-bound at ~10 tk/s whatever the thread count. Raw: `results/bench-*.csv`.

## Quality (held-out test set, 200 notes, prompt v3)

| Run | Field accuracy (TR / EN) | Valid JSON | McNemar p vs desktop Q3_K_M | p50 / p95 per note |
|---|---|---|---|---|
| Desktop Windows Q3_K_M (baseline) | 0.91 (0.91 / 0.91) | 1.0 | – | – / 4.47 s |
| Desktop Linux Q3_K_M | 0.915 (0.92 / 0.91) | 1.0 | 1.0 | 2.31 / 5.01 s |
| Desktop Linux Q4_0 | 0.93 (0.92 / 0.94) | 1.0 | 0.42 | 2.17 / 5.76 s |
| **Phone Q4_0, 6 threads (adb)** | **0.935 (0.94 / 0.93)** | **1.0** | **0.30** | **5.91 / 17.39 s** |

Phone peak server RSS during the eval: 2.9 GB. Raw: `../f1-model-eval/results/*.linux-*`, `*.phone-*`, `results/compare.*.json`.

## Thermal (10 minutes continuous extraction, Q4_0, 6 threads, adb)

- From a cool start: thermal status NONE throughout, battery 35.5 → 39.9 °C; per-request latency ~6.5 s for six minutes, ~12 s in the last two.
- Started hot right after the hour-long eval: MODERATE from the start, latency 3.9 → 11.4 s (about 3× throttling).

Raw: `results/thermal-*.csv`.

## Inside an app (`fgs-app`, Q4_0, 6 threads; a "note" is 10 consecutive blocks)

| Run | cpuset | Model load | Note p50 / p95 | Peak RSS | Thermal | Server killed |
|---|---|---|---|---|---|---|
| App in front, screen on, 10 min | `/top-app` | 5.1 s | ~47 / 86.7 s | 2.6 GB | MODERATE at 5.3 min | no |
| `dataSync` FGS, screen off, 10 min | `/foreground-boost` | – | ~65 / 95.9 s | 2.5 GB | NONE | no |
| WorkManager, charging, screen off, no `setForeground` | `/background` | 47.5 s | no answer: two requests timed out at 300 s each | 1.5 GB | NONE | no |

Raw: `results/app-*.csv`, `results/app-*-logcat.txt`.

## Exit criteria

| | Criterion | Result |
|---|---|---|
| (a) | Valid JSON 100 % and MH1 | **Pass** (Q4_0, p = 0.30, TR 0.94 / EN 0.93) |
| (b) | Note of 10 blocks, FGS, screen off, p95 ≤ 95 s (MH2) | **Borderline fail**: 95.9 s, from only 7 notes |
| (c) | Model process peak RSS ≤ 2.2 GB | **Fail**: 2.5–2.6 GB in the app, 2.9 GB under adb |
| (d) | Thermal < SEVERE over 10 minutes | **Pass** (at most MODERATE) |
| (e) | Child process not killed under FGS and WorkManager | **Pass**, but under WorkManager it did no work |
| (f) | Editor checklist (Gboard, Samsung Keyboard) | **Pass with Samsung Keyboard** (owner: "no problem"); Gboard not tried, not installed on the phone. See `editor-app/README.md` |

## Findings that change the spec

1. **Quantization:** Q4_0 for the phone (3.3× faster prompt processing than Q3_K_M, same quality). The desktop can move to the same file (one model, one quality number); the owner decides.
2. **Automatic channel:** a WorkManager job without a foreground service gets the `/background` cpuset and cannot finish a single block in five minutes. Automatic extraction needs `setForeground` (a foreground service) or must run while the app is open. Spec §8.2 (two channels) needs revisiting.
3. **Memory limit:** 2.2 GB (NFR-MOB-PERF-005) is not met by Q4_0, because repacked weights live in anonymous memory. Options: raise the limit for 8 GB phones, try `--no-repack` (slower, to be measured), or a smaller context/batch.
4. **Sustained load:** throughput drops after ~8 minutes even at thermal status NONE, and about 3× when the phone is already hot. Spec MOB-BG-003 (10-minute sessions) should plan for it.

## Decision (owner, 2026-12-09)

Ayberk chose **(a): continue with Q4_0 and 6 threads**. Applied to the spec (v1.1): §2.3 reference phone, §7.3 quantization (İK-15), §8.2 model work only in the foreground service or with the app open, WorkManager for model-free work (İK-19, MOB-BG-004/006/007/008), §13.2 model RSS limit 3.0 GB (İK-20), §18 M0 row. The desktop's move to Q4_0 is a separate decision. The editor trial (f) passed with Samsung Keyboard.

Other options were (b) try path C (LiteRT-LM, GPU) and (c) phone without on-device AI.

## Atomic saves and rescan (M2 Task 2.9, 2026-12-10)

`research/mobile-spike/atomic-test.sh` on the reference phone (SM-S731B, Android 17), debug build of `crates/pla-core/tests/atomic_kill.rs`, synthetic notes only. Raw output: `results/atomic-20261210-1845.txt`.

| Folder | Kills during a 1 MB save | Note whole after every kill | Leftover copies swept by the next writer | Unchanged rescan, 2 000 notes (3 runs) |
|---|---|---|---|---|
| `/sdcard/Documents/pla-atomic` (FUSE, where a device vault lives) | 200 / 200 | yes | yes (55 left, all removed) | 59, 85, 52 ms |
| `/data/local/tmp/pla-atomic` (like app storage) | 200 / 200 | yes | yes (18 left, all removed) | 28, 27, 27 ms |

NFR-MOB-REL-001 and MOB-VLT-004 hold on both storages; MOB-VLT-008's rescan stays far under the 1 s target, also on FUSE. The desktop (Linux, ext4 and tmpfs) gave the same result with a 22 ms rescan.

## M3 measurements in the app itself (Task 3.11, 2026-12-12)

Reference phone (SM-S731B), debug build of PLA from `main` after PR 72, Q4_0 downloaded into the app's storage, on the charger. Raw: `results/m3-perf-20261213-0024.json`, `results/m3-assistant-20261213-0034.json`, `results/compare.phone-Q4_0-t6-app.test.json`, `../f1-model-eval/results/gemma4-e2b.v3.phone-Q4_0-t6-app.test.jsonl`.

| Requirement | Measured | Result |
|---|---|---|
| MH1: valid JSON 100 %, McNemar p ≥ 0.05, field accuracy ≥ 85 % per language (the app's own `libllama_server.so` and model, the app's flags, `run-remote-eval.sh … 6 app`) | JSON 1.0; TR 0.94 / EN 0.93; p = 0.30 vs desktop Q3_K_M; 5.4 / 14.7 s per block (p50 / p95) | **Pass** |
| MH2: note of 10 blocks, foreground service, screen off, p95 ≤ 95 s (`m3-perf.py`, 21 notes; the first note of each session apart) | p50 61 s, **p95 95.3 s**, max 165 s (18 notes); first note of a session 128–221 s (model start) | **Borderline**: 0.3 s over |
| NFR-MOB-PERF-005: model process peak RSS ≤ 3.0 GB | 2.86 GB | **Pass** |
| NFR-MOB-PWR-002: status < SEVERE over 10 minutes | at most MODERATE (2), battery at most 43.4 °C | **Pass** |
| 3.12 input: assistant time to first token, warm model, ≤ 45 s without tools / ≤ 70 s with tools | without tools 67–69 s (p95 68.5 s, n = 2); with tools 89–97 s (p95 97 s, n = 3); first question with the model start 125 s | **Fail** on both |

Findings:

1. **Sessions end as designed.** 21 notes took three background sessions: the first and second ended at the 10-minute limit (MOB-BG-003), the third at the heat limit after ~7 minutes. The rest of the queue waits for PLA to come to the front (MOB-BG-006); the script does that after the phone cools. A first try right after the 15-minute quality run ended after 3.5 minutes on heat: a warm phone gets far less done in one session.
2. **MH2 is on the line.** Per-note time is the same as in the M0 spike app (95.9 s), so the real app adds no overhead. The slowest note (165 s) came late in the second session, when the phone was at MODERATE.
3. **The assistant is too slow on the phone.** Even with the model warm, the first token takes over a minute, because the assistant's prompt (instructions, tool descriptions, context) is long and the phone processes prompts at ~55 tokens/s. Task 3.12's rule gives "leave it for v1.1" unless the prompt is cut substantially.
4. **Not measured here:** the 24-hour typical day (MH3, NFR-MOB-PWR-003) needs a day of real use; `setForeground` from a Worker (open question of §8.2) was not tried.
5. **USB note:** during the first try the Linux host disabled the phone's USB port ("disabled by hub (EMI?)") and only a controller reset brought it back; long measurements over USB can be cut by the host, not by the phone.

## M3 assistant prompt for the phone (Task 3.12, 2026-12-13)

The 3.11 assistant row failed (68.5 / 97 s). This branch shortens the phone's prompt and keeps llama-server's prompt cache alive between questions. The desktop keeps its prompt; the phone's is `engine::compact()` (on for Android).

Same phone, debug build of this branch, `m3-assistant.py` unchanged, model warm after the first question:

| Question | First token | Tool |
|---|---|---|
| Merhaba (includes the model start) | 85.3 s | no |
| Bugün hangi görevlerim var? | 17.3 s | yes |
| Bu hafta neler yapmam gerekiyor? | 19.5 s | yes |
| Kısa bir not almanın en iyi yolu nedir? | 21.0 s | no |
| Pazartesi ne yapmıştım? | 21.9 s | yes |
| Bir toplantıdan önce nasıl hazırlanırım… | 21.1 s | no |

p95 without tools **21.1 s** (target 45), with tools **21.9 s** (target 70): **Pass** on both. The raw JSON of this run was lost with a scratch folder; the table is the record. That run showed four decision examples; the final code shows six (below).

The final code measured again on 2026-12-14 (`results/m3-assistant-20261214-0030.json`): first token 28.3 / 28.2 / 31.0 s with tools, 34.1 / 32.0 s without, so p95 **31.0 s** with tools and **34.1 s** without: still **Pass** on both, but about 10 s slower than the four-example run. Two more examples are about 80 prompt tokens per decision, ~2 s at ~40 tokens/s, so they explain only part of it. The phone was fast-charging during this run (battery 37–39 °C, thermal status 0); how much of the rest that explains was not separated.

Where the time went, and what changed:

1. **The cache was thrown away on every question.** Gemma 4 uses sliding-window attention, so llama-server can reuse a cached prompt only through its context checkpoints. "Time now: HH:MM" and the notes found for the question sat at the end of the system prompt, so the first changed token came before the checkpoint and the whole ~1,700-token prompt was read again. They now go in front of the question in the last user message; the system prompt stays the same from minute to minute.
2. **Background work evicted the cache.** Note extraction (~2,100 tokens) and the memory request (~1,300 tokens) started right after each answer and were cancelled by the next question, which then found no cache. On the phone they now wait until the conversation has been quiet for 60 s.
3. **Shorter prompt.** Shorter rules and tool descriptions, recent notes and memory kept; the decision rules are about half as long with the same cases.
4. **One decision fewer.** After a successful lookup (`search_notes`, `query_tasks`, `query_metrics`) for a question, the phone answers from the result instead of asking the model for another decision.

Effect on the warm first token in the app: 68–97 s before, 52–56 s with the shorter prompt alone, 42–46 s with the quiet period, 16–22 s with the cache fix.

Quality (`nl_eval assistant`, Q4_0, desktop RTX 4050, 130 cases; raw: `../nl-eval/results/m3-gpu-*.jsonl`):

| Prompt | Pass |
|---|---|
| Desktop (full) | 122/130 (94 %) |
| Phone, four examples | 120/130 (92 %) |
| Phone, six examples (final) | **124/130 (95 %)**, the same on a second run |

The phone's prompt now fails `task-no-time-copied`, `neg-hediye` and `heldout-pedometre`, which the full prompt passes. The full prompt fails `suggest-ders`, `query-bugun`, `heldout-gym-closed` and `persona-siz-*`, which the phone's prompt passes.

## M3 memory in four uses (2026-12-14)

Same phone, debug build of `main` after PR 77 (the installed APK's SHA-256 matches the build of PR 77's head, and `main` differs from it only in docs). `m3-ram.py`: every second, Android's `dumpsys meminfo` for PLA's three processes, the app, its WebView renderer (a separate, isolated process) and the model (`libllama_server.so`). PSS shares a page among the processes that map it, so the three add up; Android's TOTAL PSS includes what zram swapped out. The vault and databases were copied aside before the run and put back between the uses and after. PLA in front, screen on, on the charger (battery 59–62 %, 36–40 °C), thermal status NONE at the start of each use. Raw: `results/m3-ram-20261214-0105.json`.

| Use | Seconds | All three, PSS min / avg / max | App max | WebView max | Model max (PSS / peak RSS) | Phone's MemAvailable min |
|---|---|---|---|---|---|---|
| Idle, Today tab | 120 | 270 / 271 / **283 MB** | 208 MB | 77 MB | not running | 3,015 MB |
| Writing in today's note (~2 words/s) | 120 | 276 / 292 / **300 MB** | 212 MB | 92 MB | not running | 2,992 MB |
| Assistant, six questions, model start included | 234 | 368 / 2,177 / **3,234 MB** | 198 MB | 73 MB | 3,074 / 3,087 MB | 2,308 MB |
| … the five questions after the warm-up | 190 | 1,816 / 2,008 / 2,891 MB | 145 MB | 50 MB | 2,696 MB | 2,308 MB |
| Note extraction, 3 notes of 10 blocks | 259 | 360 / 2,339 / **3,624 MB** | 214 MB | 72 MB | 3,405 / 3,416 MB | 2,216 MB |

Findings:

1. **Without the model PLA needs about 0.3 GB** (app ~200 MB, WebView 75–90 MB); writing adds ~20 MB, all of it in the WebView.
2. **The model's peak is a start-up spike over the 3.0 GB limit.** Peak RSS (VmHWM) was 3.09 GB in the assistant run and 3.42 GB in the extraction run, against 2.86 GB in Task 3.11 (background service, screen off). The highest values come in the first ~10 s after the model starts; then it settles at 1.6–2.4 GB and falls as the phone reclaims pages. NFR-MOB-PERF-005 (peak RSS ≤ 3.0 GB) does not hold on this run. Why the peak is higher than in 3.11 (the app in front, PR 76's `--cache-ram 512`, or only how the kernel freed the model file's pages that time) was not separated.
3. **The phone kept at least 2.2 GB available** in every use; nothing was killed.
4. In the assistant run the first token came at 26–39 s after the warm-up (p95 with tools 34.7 s, without 38.8 s), still under the 45 / 70 s targets.

## Why the model's start-up peak goes over 3.0 GB (2026-12-14)

Same phone. `m3-ram-load.py` starts the installed PLA's own `libllama_server.so` (b11280) with the app's flags and samples `/proc/<pid>/status` about three times a second, splitting RSS into private memory (`RssAnon`) and pages of the mapped model file (`RssFile`). Raw: `results/m3-ram-load-20261214.json`, `results/m3-ram-load-lazy.txt`. Values in MiB, as in the table above.

| Flags on top of the app's | Runs | Peak RSS | At the peak: private / model file | Prompt speed (2,902 tokens) | Generation |
|---|---|---|---|---|---|
| none (the app as it was) | 7 | 2,572–3,874 | 1,022–1,157 / 1,959–2,786 | 43–52 tok/s | 8.5–9.2 tok/s |
| without `--cache-ram 512` | 1 | 3,438 | 1,022 / 2,415 | – | – |
| `-lm none` (read the file, no mapping) | 1 | 3,257 | 3,250 / 6 | – | – |
| **`-lzm on`** (per-layer embeddings read from disk on demand) | 6 | **2,477–2,559** | 1,124–1,205 / 1,344–1,354 | 50–56 tok/s | 9.0–9.2 tok/s |

Findings:

1. **The overshoot is the model file, not PLA.** Private memory stays at ~1.1 GB in every run. What changes is how many pages of the 3.04 GB GGUF stay mapped: llama.cpp reads the whole file while it loads and repacks the weights, and Gemma 4 E2B's per-layer embeddings (the large part that is only looked up row by row) keep their pages resident. How many the kernel has dropped by the time of the peak decides whether it lands at 2.6 or 3.9 GB, which is why Task 3.11 saw 2.86 GB and PR 78 3.09 / 3.42 GB. RSS and PSS are the same here (nothing else maps the file).
2. **Neither the app being in front nor `--cache-ram 512` causes it.** Without the app (the server alone) the peak still reached 3.87 GB; without `--cache-ram` it was 3.44 GB, inside the same spread. Reading the file without a mapping (`-lm none`) moves the same pages into private memory, which is worse.
3. **`-lzm on` removes it.** llama.cpp's lazy mode reads the per-layer embedding rows from disk when a token needs them; its default (`auto`) does that only for tensors over 4 GiB. The peak drops by ~1.1 GB, is the same in every run, and prompt and generation speed did not change (load is even faster, 2.5–3.1 s against 4.6–8 s). PLA now passes `-lzm on` on Android (`crates/pla-core/src/llm.rs`).

The four-use run again with the fix (debug build of this branch, PLA in front, `m3-ram.py`, raw `results/m3-ram-20261214-0156.json`):

| Use | Before (PR 78): model PSS max / peak RSS | After: model PSS max / peak RSS | All three PSS max, after |
|---|---|---|---|
| Assistant, model start included | 3,074 / 3,087 | 2,548 / **2,593** | 2,799 |
| Note extraction, 3 notes of 10 blocks | 3,405 / 3,416 | 2,584 / **2,544** | 2,857 |

NFR-MOB-PERF-005 (peak RSS ≤ 3.0 GB) holds with ~400 MB to spare. The assistant's first token after the warm-up came at 26–39 s (with tools 26.2 / 34.5 / 32.2 s, without 38.6 / 35.7 s), as before (26–39 s); the three notes were done at 132 / 185 / 244 s against 132 / 190 / 254 s. Idle and writing stayed at 289 / 310 MB.

## M6 semantic search on the phone (Task 6.6 b, 2026-12-26)

Same phone. `m6-embed.py` starts the installed PLA's own `libllama_server.so` (b11280) with `ServerConfig::embedding`'s flags (4 threads) and EmbeddingGemma 300M Q8_0 (334 MB), beside PLA in the background; "beside the chat model" means Gemma 4 E2B Q4_0 is up with the app's flags and has just answered on ~3,150 tokens of notes. Screen on, on the charger. Times are taken on the PC over `adb forward`, so they are slightly too high. "Cold start" is process start to the question's vector, half of the runs with the model file dropped from the page cache. Raw: `results/m6-embed.jsonl`, `results/m6-embed-*.csv`; `results/m6-embed-first/` is a first round while the phone was partly in use (a call, another app), not used here.

| | Limit | App's flags | With `--no-repack` |
|---|---|---|---|
| Cold start + question vector, alone, p50 / p95 | p95 ≤ 3 s | 2.26 / 2.73 s (20 runs; 2.57 / **3.79 s** on a warm phone) | 0.89 / 1.07 s (10 runs) |
| Same beside the chat model | p95 ≤ 3 s | 3.14 / **3.97 s** (20) | 1.02 / **1.65 s** (20); on the hot phone 1.27 / 1.80 s (10) |
| Lowest `MemAvailable` beside the chat model | ≥ 1,536 MB | **1,426 MB**; 1,192 MB with groups of 8 chunks | **1,787 MB**; hot phone 1,827 MB |
| Embedding server for a question: private / peak RSS | – | 431 / 762 MB | 68 / 387 MB |
| Question vector on a running server, p95 | – | 0.05 s | 0.07 s |
| Chunks per second, last 2 of 10 minutes | – | 4.67 | 1.47 |
| 2,000-note reference vault (3,343 chunks) at that speed | ≤ 60 min | 12 min | **38 min** |
| Thermal status / battery in those 10 minutes | below SEVERE (3) | 2 / 44.6 °C (started at 38.8) | 1 / 40.2 °C (started at 22.4) |

Findings:

1. **With the flags as they were, two limits fail beside the chat model; with `--no-repack` all hold.** llama.cpp rewrites Q8_0 weights into a faster layout when it loads: about 1.3 s of work and ~360 MB of private memory that Android cannot drop. Without it the weights stay mapped file pages.
2. **The price is indexing speed** (about a third), which stays inside the limit. Groups of 2 chunks are as fast as groups of 8 (1.56 against 1.81 chunks/s, the first on a warmer phone), and a question that comes meanwhile waits for one or two of them (up to ~2.6 s) instead of ~5 s.
3. `--no-warmup` and a smaller `-ub`/`-c` did not shorten the start in the first round.
4. The two 10-minute sessions started at different temperatures, so their heat is not a fair comparison; both stay below SEVERE.
5. Android killed no process that was doing something, only empty cached ones, as it also does without PLA.

6. With `--no-repack` a question's vector took at most 132 MB from `MemAvailable` (17 runs the sampler caught), against 238–787 MB with the app's flags: file pages stay available.

The switch is therefore on (`memory_cmds::SEMANTIC_ON_PHONE`).

## M6 semantic search in the app (Task 6.7, 2026-12-26)

`m6-semantic.py` opens a synthetic vault (228 chunks) in the installed PLA and asks "Merhaba", then six questions that share no word stem with the note that answers them. "Found" says whether the fact is in the tool results or the answer.

| Build | Semantic search | Found | First token p50 / p95 | Lowest `MemAvailable` |
|---|---|---|---|---|
| Desktop's share of found text | off | 1/6 | 38.3 / 69.4 s | 1,546 MB |
| Same | on | 3/6 | 96.5 / 113.9 s | 2,084 MB |
| At most 800 tokens found | off | 0/6 | 33.4 / 59.0 s | 2,104 MB |
| Same | on | 2/6 | 73.2 / 76.2 s | 1,941 MB |
| 800 tokens, read once | off | 0/6 | 29.5 / 43.1 s | 2,153 MB |
| Same | on | 3/6 | 42.9 / 45.5 s | 1,799 MB |

Then the questions of `m3-assistant.py` (`--m3`), against the limits of MH2: 45 s without a tool, 70 s with one. "Merhaba" is the warm-up, as there: it includes the model's start. Two of the five questions needed no tool, so their p95 is the slower of the two.

| Build | Semantic search | With a tool (3) | Without a tool (2) | "Merhaba" |
|---|---|---|---|---|
| 800 tokens, read once | on | 44.8 s | **49.0 s** | 55.1 s |
| Same | off | 41.5 s | **47.3 s** | 44.4 s |
| **600 tokens, read once (final)** | on | 37.6 s | 43.7 s | 45.2 s |

Thermal status was 2 (moderate) after the 800-token rounds and after the final build's; the rounds were asked back to back, so these are times of a warm phone. The final build was not measured with semantic search off, and its round of the six questions was cut short (see 5): the two that were answered started after 46.1 and 48.3 s, both with a tool. Indexing the 228 chunks took 133 s, after 54 s of waiting for the phone to be left alone.

1. **The notes found were read twice.** The decision and the answer differ from the end of the last user message on, and llama.cpp takes up a cached Gemma 4 prompt only where that message starts, so the notes in it were read again. The notes are now a message of their own before the question. The same llama.cpp version on the PC, ~600 tokens found: the answer reads 65 new tokens instead of 663.
2. **The question has to stay beside the instructions.** `nl_eval --compact` on the RTX 4050, 172 assistant cases (`../nl-eval/results/m6-phone-prompt-*.jsonl`): 163 with one message, 154 with notes and question together before the instructions, 163 with only the notes before (chosen). With 600 tokens 162: `heldout-gym-closed` is lost against the old prompt. Most of these cases find few notes.
3. **600 tokens instead of 800** brings the answers without a tool under the limit, by about a second on a warm phone. It finds 55 of 62 facts instead of 58 (`../retrieval-eval/RESULTS.md`); word search finds 36.
4. The model does not always use what the search finds. Six questions are too few to rate that.
5. That round ended because the camera was opened on the phone: once PLA was not in front, Android ended it for "excessive CPU" of the chat model's server (754 s in 300 s, limit 25 %), after nine questions back to back. The rule is about the chat model, not the search. One question can be enough: see the next section.

## M6 leaving PLA after a question (2026-12-27)

`m6-leave.py` asks one question, leaves PLA (home) about 9 s before Android's next look at the CPU use of apps behind, and follows PLA and the model's server. S25 FE, Android 17, a synthetic vault of 64 notes, background AI paused so that only the question uses the model.

| Build | Case | Server behind | Android counted | PLA |
|---|---|---|---|---|
| Before (4a831ae) | question answered, left | stays | 365 s | **ended** |
| Before, again | same | stays | nothing yet | lives |
| Fixed | question answered, left | gone after 1.5 s | nothing | lives |
| Fixed | left 15 s into the question | in the service until the answer | up to 168 s | lives, answer complete |
| Fixed | one note edited, left | in the service, gone 1.5 s after it | nothing | lives, note read |

1. **Why one question is enough.** Every five minutes Android compares what each process has computed with 25 % of five minutes (75 s) and ends an app behind that is over it (`checkExcessivePowerUsage`). For the app's own process the count starts anew when the app goes behind; for a process it started itself, as llama-server is, it does not. So the time spent in front counts too, as if it had been spent in those five minutes.
2. **Why not every time.** The count starts at Android's first CPU sample of the server, which other apps cause now and then. In the second run of the old build no sample fell into the question. The server also has to be up at the look: it used to stay for 90 s of every 300 s.
3. **The service is exempt**, so an answer may go on in it. In the case above 168 s were counted at most, over the limit of 75 s; Android's look at 39 s came before that, so an over-limit look during the service was not observed. That it is exempt is from the source (`PROCESS_STATE_HOME`) and from the long note sessions of M3.
4. **What it costs.** Back within 90 s, the next question used to find the model as it was: first word after 42.8 s (54.4 s without leaving). Now the model starts again: 106 s. Read-ahead while typing was off in these runs (it is part of background AI) and takes some of that. After 90 s nothing changes, the model was gone then before too.
5. The first runs were wrong: a page Playwright is attached to stays "visible" when PLA is behind, so PLA never heard that it was left. The first row is from such a run (`-attached`); the old build does nothing on leaving that would matter there. The script now lets go of the page first.
6. Found on the way: with background AI paused, waiting notes kept the service up after the answer. They no longer count; the service then ended with the answer (89.9 s after leaving) and the server 2 s later (`m6-leave-final-during.json`).
