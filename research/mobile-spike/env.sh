# Shared settings for the M0 mobile spike scripts (sourced, not run).
SPIKE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SDK="${ANDROID_HOME:-$HOME/Android/Sdk}"
ADB="${ADB:-$SDK/platform-tools/adb}"
DEV_DIR=/data/local/tmp/pla          # adb shell's writable area (spike only; the real app uses its own sandbox)
DEV_PORT=8765                        # llama-server port on the phone
HOST_PORT=18765
APP_PKG=dev.ayberkcerit.pla               # the real app (M3 measurements)                      # local side of adb forward (8765 is taken by AnkiConnect on the dev PC)
RESULTS="$SPIKE/results"
MODELS_DIR="$SPIKE/models"
# Same pinned revision as crates/pla-core/src/models/catalog.rs
HF_BASE="https://huggingface.co/unsloth/gemma-4-E2B-it-GGUF/resolve/0314792d7f1f7e229411f620751375812bb9faf2"
declare -A MODEL_SHA=(
  [gemma-4-E2B-it-Q3_K_M.gguf]=086e2f5ba85057f8f19712e3160a644728f74f323c9feeac4cd73fab11b43085
  [gemma-4-E2B-it-Q4_0.gguf]=31d3a3c630d4e71a7416498c42660dd3805066948acaec76a47e1ffac7010132
  [gemma-4-E2B-it-Q4_K_M.gguf]=740185b21d22ceb83a11c3aa62ad5842ef32c70f6096d756bbee85a1e4ec34b8
)
# Desktop server flags of the extraction baseline (results/summary.json: gemma4-e2b-q3km.v3.lowmem.test)
SERVER_FLAGS="-c 2048 -ngl 0 -np 1 --no-webui --reasoning off -fa on -ctk q8_0 -ctv q8_0 -ub 256 -b 512"

need_device() {
  [ -x "$ADB" ] || { echo "adb not found at $ADB (install platform-tools, see README.md)" >&2; exit 1; }
  [ "$("$ADB" get-state 2>/dev/null)" = device ] || { echo "no phone in 'device' state; check USB debugging" >&2; exit 1; }
}

# Peak VmRSS (kB) of a process on the phone, sampled every second until it exits or the flag file goes.
sample_rss() { # $1 = process name, $2 = output file
  local peak=0 pid rss
  while [ -e "$2.running" ]; do
    pid="$("$ADB" shell pidof "$1" 2>/dev/null | tr -d '\r' | awk '{print $1}' || true)"
    if [ -n "$pid" ]; then
      rss="$("$ADB" shell "grep VmRSS /proc/$pid/status" 2>/dev/null | awk '{print $2}' || true)"  # the process may end between the two calls
      [ -n "$rss" ] && [ "$rss" -gt "$peak" ] && peak=$rss
    fi
    sleep 1
  done
  echo "$peak" > "$2"
}

# Push a model unless the phone already has a copy of the same size; a USB drop mid-push leaves a
# truncated file, which a plain existence check would then reuse.
push_model() { # $1 = local file (symlinks followed), $2 = path on the phone
  local src size have
  src="$(readlink -f "$1")"; size="$(stat -c %s "$src")"
  # No file yet makes stat fail; with set -e and pipefail that would end the calling script.
  have="$("$ADB" shell "stat -c %s '$2' 2>/dev/null" | tr -d '\r' || true)"
  [ "$have" = "$size" ] && return 0
  "$ADB" push "$src" "$2"
  have="$("$ADB" shell "stat -c %s '$2' 2>/dev/null" | tr -d '\r' || true)"
  [ "$have" = "$size" ] || { echo "push of $(basename "$src") incomplete ($have of $size bytes)" >&2; return 1; }
}
