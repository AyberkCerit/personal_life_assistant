# M0 — mobile feasibility spike

Does Gemma 4 E2B, with the JSON-schema grammar PLA uses, run on the reference phone fast, cool and accurately enough?
Spec: `docs/superpowers/specs/2026-11-23-pla-mobile-android-design.md` §18 (M0 exit criteria a–f). Plan: `docs/superpowers/plans/2026-11-23-pla-mobile-android.md` Tasks 0.1–0.8. Both are in the repo under `docs/superpowers/`.

Nothing here is product code. Builds, sources and models land in `.cache/`, `out/` and `models/` (gitignored); measurements in `results/`.

## 1. Toolchain (Task 0.1)

Installed without sudo under `~/Android/Sdk`:

| Part | Version |
|---|---|
| Android command-line tools | 16111833 (`~/Android/Sdk/cmdline-tools/latest`) |
| Rust target | `aarch64-linux-android` |
| cargo-ndk | 4.1.2 |

The rest needs the Android SDK licence, which the owner accepts himself:

```bash
~/Android/Sdk/cmdline-tools/latest/bin/sdkmanager --sdk_root=$HOME/Android/Sdk "platform-tools" "ndk;30.0.16248370" "cmake;4.1.2" "platforms;android-36" "build-tools;36.1.0"
```

Then on the phone: Settings → About → tap Build number 7 times → Developer options → USB debugging on, connect by USB, allow the computer. Check: `~/Android/Sdk/platform-tools/adb devices` shows the phone as `device`.

## 2. Run order

```bash
./build-llama-android.sh cpu            # Task 0.2: llama-server + llama-bench, 16 KB aligned
./fetch-models.sh                       # Q3_K_M (desktop), Q4_0, Q4_K_M, SHA-256 checked
./bench.sh cpu                          # Task 0.3: speed and peak RSS per model and thread count; writes results/device.txt
./run-remote-eval.sh gemma-4-E2B-it-Q3_K_M.gguf 4   # Task 0.4: test set on the phone + McNemar vs desktop
./run-remote-eval.sh gemma-4-E2B-it-Q4_0.gguf 4
./thermal.sh gemma-4-E2B-it-Q3_K_M.gguf 4 10        # Task 0.5: 10 minutes sustained, thermal status every 15 s
```

Task 0.6, inside a real app (needs `build-tools` and `platforms;android-36`; Gradle 9.9.3 is fetched into `.cache/` with its checksum):

```bash
./app-run.sh fg     gemma-4-E2B-it-Q3_K_M.gguf 4 10   # app in front
./app-run.sh fgs    gemma-4-E2B-it-Q3_K_M.gguf 4 10   # dataSync foreground service; turn the screen off when told
./app-run.sh worker gemma-4-E2B-it-Q3_K_M.gguf 4 8    # WorkManager job; phone on the charger, screen off
```

Each prints the note p95 (10 consecutive blocks), peak RSS, max thermal headroom/status, whether the server survived, and the server's cpuset.

`./build-llama-android.sh opencl` adds the Adreno GPU build (only Q4_0/Q4_K/Q8_0 benefit; Q3_K is not an OpenCL type).

Ports: the phone's server listens on 8765; `adb forward` maps it to **18765** on the PC because AnkiConnect holds 8765 here.

## 3. What these numbers do not show

`adb shell` runs outside an app sandbox, with the screen on and the process in the foreground cpuset. Background speed, phantom-process kills and the foreground service are measured separately in Task 0.6 (a minimal APK). The editor (CodeMirror + Android keyboards) is Task 0.7.

## 4. Desktop baseline

`research/f1-model-eval/results/gemma4-e2b-q3km.v3.lowmem.test.jsonl` — held-out test set, 200 notes, field accuracy 0.91 (TR 0.91, EN 0.91), valid JSON 1.0, p95 4.47 s (4 threads, x86 desktop CPU).
