# M6 Task 6.6 (b): where it stands (2026-12-26 13:33, stopped at Ayberk's request)

Working note, to be folded into RESULTS.md when the measurement is finished. Numbers: `results/m6-embed.jsonl` (`m6-embed.py`); `results/m6-embed-first/` is the first round, while the phone was partly in use.

| Criterion | App's flags today | With `--no-repack` |
|---|---|---|
| Cold start + question vector, p95 ≤ 3 s, alone | 2.73 s cool, 3.79 s warm phone | 1.07 s |
| Same beside the chat model | **3.97 s (fails)** | 1.65 s |
| MemAvailable ≥ 1,536 MB beside the chat model | **1,426 MB (fails); 1,192 with chunk groups** | 1,787 MB |
| Embedding server's private memory / peak RSS (question) | 431 / 762 MB | 68 / 387 MB |
| 2,000-note vault (3,343 chunks) ≤ 60 min | 4.67 chunks/s in the last 2 min: 12 min | 1.81 chunks/s on a cool phone: ~31 min; 10-minute session NOT finished |
| Thermal status below SEVERE (3) in 10 min | 2, battery 44.6 °C | not finished |

No process with work was killed (only empty cached ones).

Left to do:
1. `m6-embed.py index --extra=--no-repack --tag norepack --texts <texts>` (10 min), then `cold --chat --runs 10 --extra=--no-repack --tag norepack-hot` on the hot phone. Texts: `make_reference <dir> 2000 0`, then the `embed_texts` example. Wait for a battery of 37 °C first.
2. RESULTS.md, plan and spec §7.3; then Task 6.7 with `--no-repack` on Android, `EMBED_PEAK_MB` 400, class A only, groups of 2 on the phone.
3. On the phone, `files/m6-embed/` in PLA's folder holds the search model (SHA-256 checked, copied by USB): move it to `PLA/models/` for 6.7, delete the folder at the end.
