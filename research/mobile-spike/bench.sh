#!/usr/bin/env bash
# M0 (Task 0.3): llama-bench on the phone for each quantization and thread count, with peak RSS.
# Usage: research/mobile-spike/bench.sh [cpu|opencl] [model.gguf ...]   (default: every model in models/)
# Output: results/bench-<model>-<variant>.csv (llama-bench CSV + peak_rss_kb column), results/device.txt
set -euo pipefail
source "$(dirname "$0")/env.sh"
VARIANT="${1:-cpu}"
shift || true
need_device
mkdir -p "$RESULTS"

{
  echo "date: $(date -Iseconds)"
  for p in ro.product.manufacturer ro.product.model ro.soc.model ro.build.version.release ro.build.version.sdk; do
    echo "$p: $("$ADB" shell getprop $p | tr -d '\r')"
  done
  "$ADB" shell head -1 /proc/meminfo | tr -d '\r'
  "$ADB" shell "grep -m1 Features /proc/cpuinfo" | tr -d '\r'
  echo "cores: $("$ADB" shell nproc | tr -d '\r')"
} > "$RESULTS/device.txt"
cat "$RESULTS/device.txt"

"$ADB" shell mkdir -p "$DEV_DIR"
"$ADB" push "$SPIKE/out/$VARIANT/llama-bench" "$DEV_DIR/" >/dev/null
CORES="$("$ADB" shell nproc | tr -d '\r')"
[ -n "${THREADS:-}" ] || { THREADS="2 4"; [ "$CORES" -ge 8 ] && THREADS="2 4 6"; }  # THREADS="6" reruns one count

MODELS=("$@"); [ ${#MODELS[@]} -gt 0 ] && MODELS=("${MODELS[@]/#/$MODELS_DIR/}") || MODELS=("$MODELS_DIR"/*.gguf)
for model in "${MODELS[@]}"; do
  name="$(basename "$model")"
  push_model "$model" "$DEV_DIR/$name"
  out="$RESULTS/bench-${name%.gguf}-$VARIANT.csv"
  : > "$out"
  for t in $THREADS; do
    flag="$RESULTS/.rss-$t"; touch "$flag.running"
    sample_rss llama-bench "$flag" &
    sampler=$!
    "$ADB" shell "cd $DEV_DIR && ./llama-bench -m $name -t $t -p 512,1024 -n 128 -fa 1 -ctk q8_0 -ctv q8_0 -r 3 -o csv" \
      | tr -d '\r' > "$RESULTS/.bench.csv"
    rm -f "$flag.running"; wait "$sampler"
    peak="$(cat "$flag")"; rm -f "$flag"
    if [ ! -s "$out" ]; then head -1 "$RESULTS/.bench.csv" | sed 's/$/,peak_rss_kb/' >> "$out"; fi
    tail -n +2 "$RESULTS/.bench.csv" | sed "s/\$/,$peak/" >> "$out"
    echo "$name t=$t peak_rss=${peak} kB"
  done
done
rm -f "$RESULTS/.bench.csv"
echo "ok: CSVs in $RESULTS"
