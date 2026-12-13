"""Where the model's start-up peak RSS comes from: the installed PLA's own llama-server and model, started
by hand with the app's flags plus the ones given, sampled ~3 times a second from /proc/<pid>/status
(VmRSS, VmHWM, RssAnon: private memory, RssFile: pages of the mapped model file).

Usage: python3 m3-ram-load.py <tag> [extra llama-server flags]      e.g.  m3-ram-load.py lazy -lzm on
(phone on USB, PLA debug build with the model downloaded; PLA is stopped first, nothing of it is changed)
After the server listens it gets three requests: ~2,900 tokens of notes with a question, a second question
on the same notes (prompt cache), and "Merhaba". Prints load time, prompt/generation speed and the peaks;
raw samples go to results/m3-ram-load-<tag>.txt
"""
import json
import re
import subprocess
import sys
import time
import urllib.request

from m3_common import ADB, HERE, PKG, adb, run_as

PORT = 5599
SAMPLER = r"""TAG=$1; LIB=$2; M=$3; shift 3
rm -f files/ram-load.done
$LIB -m $M "$@" > files/ram-load.log 2>&1 &
P=$!; : > files/ram-load.txt; i=0
while [ $i -lt 900 ] && [ -d /proc/$P ] && [ ! -e files/ram-load.done ]; do
  echo "$i $(grep -E 'VmRSS|VmHWM|RssAnon|RssFile' /proc/$P/status | tr -s ' ' | tr '\n' ' ') $(grep MemAvailable /proc/meminfo | tr -s ' ')" >> files/ram-load.txt
  sleep 0.25; i=$((i+1))
done
kill $P; wait $P 2>/dev/null
"""
APP_FLAGS = "-t 6 -c 8192 -ngl 0 -np 1 --host 127.0.0.1 --port {port} --reasoning off -fa on -ctk q8_0 -ctv q8_0 -ub 256 -b 512 --cache-ram 512 --no-webui"
NOTES = ("Bugün sabah erkenden kalktım ve kahvaltıdan sonra yürüyüşe çıktım. Öğleden sonra toplantı vardı, proje planını "
         "konuştuk ve yeni görevleri paylaştık. Akşam kitap okudum, yarın için alışveriş listesi hazırlamam gerekiyor. "
         "Haftaya doktor randevusu var, unutmamalıyım. ") * 40
ASKS = [(NOTES, "Bu notlardan görevleri çıkar."), (NOTES, "Yarın ne yapmam gerekiyor?"), ("", "Merhaba")]


def ask(system, question):
    msgs = ([{"role": "system", "content": system}] if system else []) + [{"role": "user", "content": question}]
    body = json.dumps({"messages": msgs, "max_tokens": 32, "cache_prompt": True}).encode()
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}/v1/chat/completions", body, {"Content-Type": "application/json"})
    t = time.time()
    tm = json.load(urllib.request.urlopen(req, timeout=600)).get("timings", {})
    return {"prompt_n": tm.get("prompt_n"), "prompt_tps": round(tm.get("prompt_per_second", 0), 1),
            "gen_tps": round(tm.get("predicted_per_second", 0), 1), "wall_s": round(time.time() - t, 1)}


def main():
    tag, extra = sys.argv[1], sys.argv[2:]
    lib = re.search(r"legacyNativeLibraryDir=(\S+)", adb("shell", "dumpsys", "package", PKG)).group(1) + "/arm64/libllama_server.so"
    model = json.loads(run_as("cat PLA/settings.json"))["model_path"]
    adb("shell", "am", "force-stop", PKG)
    subprocess.run([ADB, "shell", f"cat > /data/local/tmp/ram-load.sh && chmod 644 /data/local/tmp/ram-load.sh"], input=SAMPLER, text=True, check=True)
    adb("forward", f"tcp:{PORT}", f"tcp:{PORT}")
    flags = APP_FLAGS.format(port=PORT) + " " + " ".join(extra)
    srv = subprocess.Popen([ADB, "shell", f"run-as {PKG} sh /data/local/tmp/ram-load.sh {tag} '{lib}' {model} {flags}"])
    t0 = time.time()
    while True:
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{PORT}/health", timeout=2).read()
            break
        except Exception:
            if time.time() - t0 > 120:
                sys.exit("the server did not start: " + run_as("tail -3 files/ram-load.log", check=False))
            time.sleep(0.3)
    load_s = round(time.time() - t0, 1)
    answers = [ask(*a) for a in ASKS]
    time.sleep(3)
    run_as("touch files/ram-load.done")
    srv.wait()
    raw = run_as("cat files/ram-load.txt")
    run_as("rm -f files/ram-load.txt files/ram-load.log files/ram-load.done")
    adb("shell", "rm", "-f", "/data/local/tmp/ram-load.sh")
    adb("forward", "--remove", f"tcp:{PORT}", check=False)
    (HERE / "results" / f"m3-ram-load-{tag}.txt").write_text(raw)
    rows = [{k: int(v) // 1024 for k, v in re.findall(r"(\w+):\s+(\d+) kB", line)} for line in raw.splitlines()]
    rows = [r for r in rows if r]
    peak = max(rows, key=lambda r: r["VmRSS"])
    print(json.dumps({"tag": tag, "flags": extra, "load_s": load_s, "answers": answers, "peak_rss_mib": peak["VmRSS"],
                      "at_peak_anon_mib": peak["RssAnon"], "at_peak_file_mib": peak["RssFile"], "vmhwm_mib": rows[-1]["VmHWM"],
                      "max_anon_mib": max(r["RssAnon"] for r in rows), "min_mem_available_mib": min(r["MemAvailable"] for r in rows)}))


if __name__ == "__main__":
    main()
