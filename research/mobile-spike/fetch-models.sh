#!/usr/bin/env bash
# M0 (Task 0.3 Step 1): fetch the quantizations to compare into research/mobile-spike/models and verify SHA-256.
# Q3_K_M is linked from the desktop app's model folder when it is already there.
set -euo pipefail
source "$(dirname "$0")/env.sh"
mkdir -p "$MODELS_DIR"
DESKTOP="$HOME/.local/share/PLA/models/gemma-4-E2B-it-Q3_K_M.gguf"
[ -f "$DESKTOP" ] && [ ! -e "$MODELS_DIR/gemma-4-E2B-it-Q3_K_M.gguf" ] && ln -s "$DESKTOP" "$MODELS_DIR/"
for f in "${!MODEL_SHA[@]}"; do
  dst="$MODELS_DIR/$f"
  if [ ! -e "$dst" ]; then
    echo "downloading $f"
    # Resume after dropped connections (curl's --retry does not cover HTTP/2 stream resets, exit 92).
    ok=0
    for attempt in $(seq 1 30); do
      if curl -fL --http1.1 --retry 3 -sS -C - -o "$dst.part" "$HF_BASE/$f"; then ok=1; break; fi
      echo "attempt $attempt stopped at $(stat -c %s "$dst.part" 2>/dev/null || echo 0) bytes, resuming" >&2
      sleep $(( attempt < 5 ? 5 : 30 ))  # longer waits when the network itself is gone
    done
    # Keep the .part name on failure so the next run resumes instead of skipping a truncated file.
    [ "$ok" = 1 ] || { echo "giving up on $f; rerun to resume" >&2; exit 1; }
    mv "$dst.part" "$dst"
  fi
  echo "${MODEL_SHA[$f]}  $dst" | sha256sum -c -
done
