#!/usr/bin/env bash
# M0 (Task 0.5): 10 minutes of continuous extraction on the phone; thermal status and battery temperature every 15 s.
# Usage: research/mobile-spike/thermal.sh <model file name> [threads] [minutes]
# Output: results/thermal-<model>-t<threads>.csv (elapsed_s, thermal_status, battery_temp_c, requests_done, last_latency_s)
set -euo pipefail
source "$(dirname "$0")/env.sh"
MODEL="${1:?model file name}"; THREADS="${2:-4}"; MINUTES="${3:-10}"
need_device
EVAL="$SPIKE/../f1-model-eval"
OUT="$RESULTS/thermal-${MODEL%.gguf}-t$THREADS.csv"
mkdir -p "$RESULTS"

"$ADB" shell 'kill $(pidof llama-server)' 2>/dev/null || true
"$ADB" shell "cd $DEV_DIR && nohup ./llama-server -m $MODEL -t $THREADS $SERVER_FLAGS --host 127.0.0.1 --port $DEV_PORT > server.log 2>&1 < /dev/null" < /dev/null &
# adb shell does not return while the server runs (even with nohup/setsid/-n -T), so it is backgrounded here.
"$ADB" forward "tcp:$HOST_PORT" "tcp:$DEV_PORT"
cleanup() { "$ADB" shell 'kill $(pidof llama-server)' 2>/dev/null || true; "$ADB" forward --remove "tcp:$HOST_PORT" 2>/dev/null || true; }
trap cleanup EXIT
until curl -sf "http://127.0.0.1:$HOST_PORT/health" >/dev/null; do sleep 1; done

python3 - "$EVAL" "$HOST_PORT" "$((MINUTES * 60))" "$OUT" "$ADB" <<'EOF'
import json, subprocess, sys, threading, time
from pathlib import Path
eval_dir, port, seconds, out, adb = Path(sys.argv[1]), sys.argv[2], int(sys.argv[3]), sys.argv[4], sys.argv[5]
sys.path.insert(0, str(eval_dir))
import os; os.environ["REMOTE"] = f"http://127.0.0.1:{port}"; os.environ["PROMPT"] = "v3"  # same prompt as the desktop baseline
import run_eval  # reuses the exact request body of the extraction eval
data = [json.loads(l) for l in (eval_dir / "data" / "test.jsonl").read_text(encoding="utf-8").splitlines()]
state = {"done": 0, "last": 0.0}
stop = time.monotonic() + seconds

def load():
    i = 0
    while time.monotonic() < stop:
        ex = data[i % len(data)]; i += 1
        _, dt = run_eval.ask(ex["ref"], ex["text"])
        state["done"] += 1; state["last"] = dt

def sh(cmd):
    return subprocess.run([adb, "shell", cmd], capture_output=True, text=True).stdout

t = threading.Thread(target=load, daemon=True); t.start()
start = time.monotonic()
with open(out, "w") as f:
    f.write("elapsed_s,thermal_status,battery_temp_c,requests_done,last_latency_s\n")
    while time.monotonic() < stop:
        status = next((l.split(":")[1].strip() for l in sh("dumpsys thermalservice").splitlines() if l.strip().startswith("Thermal Status")), "")
        temp = next((int(l.split(":")[1]) / 10 for l in sh("dumpsys battery").splitlines() if "temperature" in l), "")
        f.write(f"{int(time.monotonic() - start)},{status},{temp},{state['done']},{state['last']:.2f}\n"); f.flush()
        print(f"{int(time.monotonic() - start):4d}s status={status} temp={temp}C done={state['done']} last={state['last']:.1f}s", flush=True)
        time.sleep(15)
t.join(timeout=120)
EOF
echo "ok: $OUT"
