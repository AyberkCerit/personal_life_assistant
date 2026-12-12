#!/usr/bin/env bash
# M0 (Task 0.4): run the extraction test set against llama-server on the phone and compare with the desktop run.
# Usage: research/mobile-spike/run-remote-eval.sh <model file name> [threads] [cpu|opencl|app]
#   e.g. run-remote-eval.sh gemma-4-E2B-it-Q3_K_M.gguf 4
#   M3 (Task 3.11): run-remote-eval.sh gemma-4-E2B-it-Q4_0.gguf 6 app  serves the installed PLA's own
#   libllama_server.so and the model it downloaded, as the app's user (run-as), with the app's flags.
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

PROC=llama-server
if [ "$VARIANT" = app ]; then
  # the server and model the app itself uses; ServerConfig::args on ARM (pla-core llm.rs), 6 threads (İK-15)
  PROC=libllama_server.so
  LIB="$("$ADB" shell pm path "$APP_PKG" | tr -d '\r' | sed -n 's/^package://p' | head -1)"; LIB="${LIB%/base.apk}/lib/arm64/libllama_server.so"
  "$ADB" shell am force-stop "$APP_PKG"
  "$ADB" shell "run-as $APP_PKG sh -c 'cd PLA && nohup $LIB -m models/$MODEL -t $THREADS -c 8192 -ngl 0 -np 1 --host 127.0.0.1 --port $DEV_PORT --reasoning off -fa on -ctk q8_0 -ctv q8_0 -ub 256 -b 512 --cache-ram 512 --no-webui > /dev/null 2>&1 < /dev/null'" < /dev/null &
else
"$ADB" shell mkdir -p "$DEV_DIR"
"$ADB" push "$SPIKE/out/$VARIANT/llama-server" "$DEV_DIR/" >/dev/null
push_model "$MODELS_DIR/$MODEL" "$DEV_DIR/$MODEL"
"$ADB" shell 'kill $(pidof llama-server)' 2>/dev/null || true
"$ADB" shell "cd $DEV_DIR && nohup ./llama-server -m $MODEL -t $THREADS $SERVER_FLAGS --host 127.0.0.1 --port $DEV_PORT > server.log 2>&1 < /dev/null" < /dev/null &
fi
# adb shell does not return while the server runs (even with nohup/setsid/-n -T), so it is backgrounded here.
"$ADB" forward "tcp:$HOST_PORT" "tcp:$DEV_PORT"

flag="$RESULTS/.rss-eval"; mkdir -p "$RESULTS"; touch "$flag.running"
sample_rss "$PROC" "$flag" &
sampler=$!
cleanup() { rm -f "$flag.running"; if [ "$PROC" = llama-server ]; then "$ADB" shell 'kill $(pidof llama-server)' 2>/dev/null || true; else "$ADB" shell "run-as $APP_PKG sh -c 'kill \$(pidof $PROC)'" 2>/dev/null || true; fi; "$ADB" forward --remove "tcp:$HOST_PORT" 2>/dev/null || true; }
trap cleanup EXIT

(cd "$EVAL" && [ -f data/test.jsonl ] || python3 testset.py >/dev/null)
(cd "$EVAL" && REMOTE="http://127.0.0.1:$HOST_PORT" DATA=test PROMPT=v3 TAG="$TAG" CTX=2048 \
  EXTRA="-fa on -ctk q8_0 -ctv q8_0 -ub 256 -b 512" python3 run_eval.py "$KEY")

rm -f "$flag.running"; wait "$sampler"
echo "peak llama-server RSS on phone: $(cat "$flag") kB" | tee "$RESULTS/rss-eval${TAG}.txt"
rm -f "$flag"
python3 "$EVAL/compare_runs.py" "$EVAL/results/gemma4-e2b-q3km.v3.lowmem.test.jsonl" "$EVAL/results/$KEY.v3$TAG.jsonl" \
  | tee "$RESULTS/compare${TAG}.json"
