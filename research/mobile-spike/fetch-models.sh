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
    curl -fL --retry 3 -C - -o "$dst.part" "$HF_BASE/$f"
    mv "$dst.part" "$dst"
  fi
  echo "${MODEL_SHA[$f]}  $dst" | sha256sum -c -
done
