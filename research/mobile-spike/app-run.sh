#!/usr/bin/env bash
# M0 (Task 0.6): build and install the spike app, put the model into its files dir, run one mode, pull the CSV.
# Usage: research/mobile-spike/app-run.sh <fg|fgs|worker> [model file] [threads] [minutes]
#   fgs:    turn the screen off right after the run starts (the script waits for the result file).
#   worker: keep the phone on the charger; the job needs it and runs at most 8 minutes.
# Output: results/app-<mode>-<timestamp>.csv (+ .answers.jsonl, .server.log)
set -euo pipefail
source "$(dirname "$0")/env.sh"
MODE="${1:?fg|fgs|worker}"; MODEL="${2:-gemma-4-E2B-it-Q3_K_M.gguf}"; THREADS="${3:-4}"; MINUTES="${4:-10}"
PKG=dev.ayberkcerit.plaspike
APP="$SPIKE/fgs-app"
GRADLE_VERSION=9.9.3
need_device

# 1. server binary into jniLibs (named lib*.so so the package manager extracts it to nativeLibraryDir)
mkdir -p "$APP/app/src/main/jniLibs/arm64-v8a"
cp "$SPIKE/out/cpu/llama-server" "$APP/app/src/main/jniLibs/arm64-v8a/libllama_server.so"
[ -f "$APP/app/src/main/assets/requests.jsonl" ] || python3 "$SPIKE/make_requests.py"

# 2. Gradle (no wrapper in the repo; a pinned distribution in .cache, checksum verified)
G="$SPIKE/.cache/gradle-$GRADLE_VERSION"
if [ ! -x "$G/bin/gradle" ]; then
  mkdir -p "$SPIKE/.cache"
  zip="$SPIKE/.cache/gradle-$GRADLE_VERSION-bin.zip"
  curl -fsSL -o "$zip" "https://services.gradle.org/distributions/gradle-$GRADLE_VERSION-bin.zip"
  GRADLE_SHA="$(curl -fsSL "https://services.gradle.org/distributions/gradle-$GRADLE_VERSION-bin.zip.sha256")"
  echo "$GRADLE_SHA  $zip" | sha256sum -c -
  unzip -q -o "$zip" -d "$SPIKE/.cache"
fi
export ANDROID_HOME="$SDK"
(cd "$APP" && "$G/bin/gradle" --quiet assembleDebug)
APK="$APP/app/build/outputs/apk/debug/app-debug.apk"
ZIPALIGN="$(ls -d "$SDK"/build-tools/* | sort -V | tail -1)/zipalign"  # Gradle may add a second build-tools
"$ZIPALIGN" -c -P 16 -v 4 "$APK" | tail -1
"$ADB" install -r -g "$APK" >/dev/null

# 3. model into the app's external files dir (readable by the app without permissions)
FILES="/sdcard/Android/data/$PKG/files"
# The app must create its files dir itself (MainActivity does on an idle start); if the shell makes
# it, the model pushed into it is unreadable to the app.
if [ "$("$ADB" shell stat -c %U "$FILES" 2>/dev/null | tr -d '\r')" != "$("$ADB" shell stat -c %U "/sdcard/Android/data/$PKG" 2>/dev/null | tr -d '\r')" ]; then
  "$ADB" shell rm -rf "$FILES"
fi
"$ADB" shell am start -W -n "$PKG/.MainActivity" >/dev/null
"$ADB" shell am force-stop "$PKG"
"$ADB" shell "[ -f $FILES/$MODEL ]" && [ "$("$ADB" shell stat -c %s "$FILES/$MODEL" | tr -d '\r')" = "$(stat -c %s "$(readlink -f "$MODELS_DIR/$MODEL")")" ] \
  || "$ADB" push "$(readlink -f "$MODELS_DIR/$MODEL")" "$FILES/$MODEL"

# 4. run
before="$("$ADB" shell ls "$FILES/results" 2>/dev/null | tr -d '\r' | grep "^$MODE-.*\.csv$" || true)"
"$ADB" logcat -c
"$ADB" shell am start -n "$PKG/.MainActivity" --es mode "$MODE" --es model "$MODEL" --ei threads "$THREADS" --ei minutes "$MINUTES" >/dev/null
if [ "$MODE" != fg ]; then
  sleep 5; "$ADB" shell input keyevent KEYCODE_SLEEP  # screen off, as in real background use
  echo ">>> screen turned off (keep the charger in for worker)"
fi
limit=$(( (MINUTES + 5) * 60 )); [ "$MODE" = worker ] && limit=$(( 60 * 60 ))
for ((s = 0; s < limit; s += 15)); do
  sleep 15
  if "$ADB" logcat -d -s PlaSpike:I | grep -qE "done:|failed"; then break; fi
done
# Only this app's own lines and kill/phantom notices: the full log carries other apps' activity.
"$ADB" logcat -d | grep -E " PlaSpike|PhantomProcess|[Ee]xcessive cpu|Killing [0-9]+:$PKG" > "$RESULTS/app-$MODE-logcat.txt" || true

# 5. pull the newest result of this mode
mkdir -p "$RESULTS"
new="$("$ADB" shell ls "$FILES/results" | tr -d '\r' | grep "^$MODE-.*\.csv$" | sort | tail -1)"
[ -n "$new" ] && ! grep -qx "$new" <<<"$before" || { echo "no new result; see $RESULTS/app-$MODE-logcat.txt" >&2; exit 1; }
stem="${new%.csv}"
for ext in csv answers.jsonl server.log; do "$ADB" pull "$FILES/results/$stem.$ext" "$RESULTS/app-$stem.$ext" >/dev/null || true; done
python3 - "$RESULTS/app-$stem.csv" <<'EOF'
import csv, sys
rows = [r for r in csv.DictReader(l for l in open(sys.argv[1]) if not l.startswith("#"))]
notes = sorted(float(r["note_s"]) for r in rows if r["note_s"])
rss = max((int(r["rss_kb"]) for r in rows if r["rss_kb"]), default=0)
p95 = notes[min(len(notes) - 1, round(0.95 * (len(notes) - 1)))] if notes else None
print(f"requests={len(rows)} notes={len(notes)} note_p95_s={p95} peak_rss_mb={rss // 1024} "
      f"max_headroom={max(float(r['headroom']) for r in rows if r['headroom'] not in ('', 'NaN')):.3f} "
      f"max_status={max(int(r['thermal_status']) for r in rows)} server_alive_at_end={rows[-1]['server_alive']} "
      f"cpusets={sorted({r['cpuset'] for r in rows})}")
EOF
