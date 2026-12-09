#!/usr/bin/env bash
# M0 (Task 0.4): run the extraction test set against llama-server on the phone and compare with the desktop run.
# Usage: research/mobile-spike/run-remote-eval.sh <model file name> [threads] [cpu|opencl]
#   e.g. run-remote-eval.sh gemma-4-E2B-it-Q3_K_M.gguf 4
# Output: research/f1-model-eval/results/<key>.v3.phone-<tag>.test.jsonl, peak RSS, and compare_runs.py verdict (MH1).
set -euo pipefail
source "$(dirname "$0")/env.sh"
MODEL="${1:?model file name}"; THREADS="${2:-4}"; VARIANT="${3:-cpu}"
need_device
EVAL="$SPIKE/../f1-model-eval"
case "$MODEL" in
  *Q3_K_M*) KEY=gemma4-e2b-q3km ;;
  *) KEY=gemma4-e2b ;;  # run_eval only needs a key for naming; the file served is $MODEL
esac
TAG=".phone-$(echo "${MODEL%.gguf}" | sed 's/.*-it-//')-t$THREADS-$VARIANT.test"

"$ADB" shell mkdir -p "$DEV_DIR"
"$ADB" push "$SPIKE/out/$VARIANT/llama-server" "$DEV_DIR/" >/dev/null
push_model "$MODELS_DIR/$MODEL" "$DEV_DIR/$MODEL"
"$ADB" shell 'kill $(pidof llama-server)' 2>/dev/null || true
"$ADB" shell "cd $DEV_DIR && nohup ./llama-server -m $MODEL -t $THREADS $SERVER_FLAGS --host 127.0.0.1 --port $DEV_PORT > server.log 2>&1 < /dev/null" < /dev/null &
# adb shell does not return while the server runs (even with nohup/setsid/-n -T), so it is backgrounded here.
"$ADB" forward "tcp:$HOST_PORT" "tcp:$DEV_PORT"

flag="$RESULTS/.rss-eval"; mkdir -p "$RESULTS"; touch "$flag.running"
sample_rss llama-server "$flag" &
sampler=$!
cleanup() { rm -f "$flag.running"; "$ADB" shell 'kill $(pidof llama-server)' 2>/dev/null || true; "$ADB" forward --remove "tcp:$HOST_PORT" 2>/dev/null || true; }
trap cleanup EXIT

(cd "$EVAL" && [ -f data/test.jsonl ] || python3 testset.py >/dev/null)
(cd "$EVAL" && REMOTE="http://127.0.0.1:$HOST_PORT" DATA=test PROMPT=v3 TAG="$TAG" CTX=2048 \
  EXTRA="-fa on -ctk q8_0 -ctv q8_0 -ub 256 -b 512" python3 run_eval.py "$KEY")

rm -f "$flag.running"; wait "$sampler"
echo "peak llama-server RSS on phone: $(cat "$flag") kB" | tee "$RESULTS/rss-eval${TAG}.txt"
rm -f "$flag"
python3 "$EVAL/compare_runs.py" "$EVAL/results/gemma4-e2b-q3km.v3.lowmem.test.jsonl" "$EVAL/results/$KEY.v3$TAG.jsonl" \
  | tee "$RESULTS/compare${TAG}.json"
