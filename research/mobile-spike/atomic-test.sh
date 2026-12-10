#!/usr/bin/env bash
# Mobile M2 Task 2.9 (NFR-MOB-REL-001, MOB-VLT-004/-008): atomic note saves under SIGKILL, and the
# unchanged-vault rescan time, on the phone. Builds pla-core's ignored `atomic_kill` test for
# arm64, pushes it, and runs it in two folders: shared storage (FUSE, where a device vault lives)
# and adb's own area (like the app's private storage). A synthetic vault only; no real notes.
# Usage: research/mobile-spike/atomic-test.sh [rounds]   (default 200)
# Output: results/atomic-<date>.txt
set -euo pipefail
source "$(dirname "$0")/env.sh"
ROUNDS="${1:-200}"
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$(ls -d "$SDK"/ndk/* 2>/dev/null | tail -1)}"
need_device
mkdir -p "$RESULTS"
REPO="$(cd "$SPIKE/../.." && pwd)"
BIN_DIR=/data/local/tmp/pla-atomic-bin

(cd "$REPO" && cargo ndk -t arm64-v8a test -p pla-core --test atomic_kill --no-run)
TARGET="$(cd "$REPO" && cargo metadata --format-version 1 --no-deps | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')"
exe="$(ls -t "$TARGET"/aarch64-linux-android/debug/deps/atomic_kill-* 2>/dev/null | grep -v '\.d$' | head -1)"
[ -n "$exe" ] && [ -f "$exe" ] || { echo "the arm64 test binary was not built (cargo ndk test --no-run)" >&2; exit 1; }
"$ADB" shell mkdir -p "$BIN_DIR/tmp"
"$ADB" push "$exe" "$BIN_DIR/atomic_kill" >/dev/null
"$ADB" shell chmod 755 "$BIN_DIR/atomic_kill"

out="$RESULTS/atomic-$(date +%Y%m%d-%H%M).txt"
{
  echo "date: $(date -Iseconds)"
  echo "device: $("$ADB" shell getprop ro.product.model | tr -d '\r'), Android $("$ADB" shell getprop ro.build.version.release | tr -d '\r')"
  for dir in /sdcard/Documents/pla-atomic /data/local/tmp/pla-atomic; do
    echo "== $dir"
    "$ADB" shell "mkdir -p $dir && cd $BIN_DIR && TMPDIR=$BIN_DIR/tmp PLA_ATOMIC_DIR=$dir PLA_ATOMIC_ROUNDS=$ROUNDS \
      ./atomic_kill --ignored --test-threads 1 --nocapture 2>&1; rm -rf $dir" | tr -d '\r' \
      | grep -E 'rounds in|rescan of|panicked|test result'
  done
} | tee "$out"
"$ADB" shell rm -rf "$BIN_DIR"
grep -q 'FAILED\|panicked' "$out" && { echo "FAILED, see $out" >&2; exit 1; }
echo "PASS, see $out"
