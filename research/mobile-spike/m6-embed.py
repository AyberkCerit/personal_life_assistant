"""What semantic search costs on the phone (mobile M6 Task 6.6 b): the installed PLA's own llama-server with
`ServerConfig::embedding`'s flags, started by hand beside PLA (which is left alone, in the background).

Usage: python3 m6-embed.py <phase> [options]
  cold  [--chat] [--runs 20]    start + first question vector, half of the runs with the model file dropped from the page cache
  warm  [--chat] [--runs 20]    question vector on a running server, then --groups groups of 8 chunks
  index [--minutes 10]          groups of 8 chunks without a pause: speed, thermal status, battery temperature
Options: --texts <file> (embed_texts output, for warm and index), --threads 4, --chat (the chat model is up and has
answered a question on ~2,900 tokens of notes; the same sampler reads both servers).
Before the first run, in the app's folder files/m6-embed/: the embedding model, and `evict` (posix_fadvise DONTNEED) for cold.
Every run adds one JSON line to results/m6-embed.jsonl; the samples go to results/m6-embed-<phase>.csv.
"""
import argparse
import json
import re
import subprocess
import threading
import time
import urllib.error
import urllib.request

from m3_common import ADB, HERE, PKG, adb, pct, run_as

DIR = "files/m6-embed"
MODEL = f"{DIR}/embeddinggemma-300M-Q8_0.gguf"
EMBED_PORT, CHAT_PORT = 5598, 5599
EMBED_FLAGS = "-t {t} -c 2048 -ngl 0 -np 1 --host 127.0.0.1 --port {port} -ub 2048 -b 2048 --embeddings --no-webui"
CHAT_FLAGS = ("-t 6 -c 8192 -ngl 0 -np 1 --host 127.0.0.1 --port {port} --reasoning off -fa on -ctk q8_0 -ctv q8_0 "
              "-ub 256 -b 512 --cache-ram 512 -lzm on --no-webui")
QUESTIONS = ["Dişçi randevum ne zaman?", "Arabayı en son ne zaman servise götürdüm?", "Geçen hafta toplantıda ne karar aldık?",
             "What did I decide about the budget?", "Annemin doğum günü için ne almayı düşünüyordum?"]
SAMPLER = """rm -f {d}/stop; : > {d}/samples
while [ ! -e {d}/stop ]; do
  L="$(date +%s.%N) $(grep MemAvailable /proc/meminfo | tr -s " ")"
  for n in embed chat; do p=$(cat {d}/$n.pid 2>/dev/null); [ -n "$p" ] && [ -d /proc/$p ] && L="$L $n $(grep -E "VmRSS|VmHWM|RssAnon|RssFile" /proc/$p/status | tr -s "\\t " " " | tr "\\n" " ")"; done
  echo "$L" >> {d}/samples; sleep 0.2
done""".format(d=DIR)


def shell_bg(script):
    """A script in the app's sandbox, kept running by its own adb connection."""
    return subprocess.Popen([ADB, "shell", f"run-as {PKG} sh"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, text=True), script


def spawn(script):
    p, s = shell_bg(script)
    p.stdin.write(s + "\n")
    p.stdin.close()
    return p


def start(name, lib, model, flags, port):
    t = time.monotonic()
    p = spawn(f"echo $$ > {DIR}/{name}.pid; exec {lib} -m {model} {flags} > {DIR}/{name}.log 2>&1")
    while True:
        try:
            urllib.request.urlopen(f"http://127.0.0.1:{port}/health", timeout=2).read()
            return p, time.monotonic() - t
        except (urllib.error.URLError, ConnectionError, OSError):
            if p.poll() is not None or time.monotonic() - t > 90:
                raise SystemExit(f"{name} did not start: " + run_as(f"tail -5 {DIR}/{name}.log", check=False))
            time.sleep(0.02)


def stop(name, p):
    run_as(f"kill $(cat {DIR}/{name}.pid); rm -f {DIR}/{name}.pid", check=False)
    p.wait(timeout=20)


def post(port, path, body):
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", json.dumps(body).encode(), {"Content-Type": "application/json"})
    t = time.monotonic()
    return json.load(urllib.request.urlopen(req, timeout=600)), time.monotonic() - t


def embed(texts):
    answer, dt = post(EMBED_PORT, "/v1/embeddings", {"input": texts})
    assert len(answer["data"]) == len(texts) and len(answer["data"][0]["embedding"]) == 768
    return dt, answer.get("usage", {}).get("prompt_tokens", 0)


def question(i):
    return [f"task: search result | query: {QUESTIONS[i % len(QUESTIONS)]}"]


def stats(xs):
    return {"p50": round(pct(xs, 0.5), 2), "p95": round(pct(xs, 0.95), 2), "max": round(max(xs), 2), "all": [round(x, 2) for x in xs]}


def heat():
    out = adb("shell", "dumpsys thermalservice; dumpsys battery")
    hal = out.split("Current temperatures from HAL")[-1]
    skin = re.search(r"mValue=([\d.]+), mType=\d+, mName=SKIN", hal)
    return {"thermal": int(re.search(r"Thermal Status: (\d)", out).group(1)), "battery_c": int(re.search(r"^  temperature: (\d+)", out, re.M).group(1)) / 10,
            "skin_c": float(skin.group(1)) if skin else None, "level": int(re.search(r"^  level: (\d+)", out, re.M).group(1))}


def keep_awake(done):
    while not done.is_set():
        adb("shell", "input", "keyevent", "KEYCODE_WAKEUP", check=False)
        done.wait(10)


def logcat(*args):
    return subprocess.run([ADB, "logcat", "-d", *args], capture_output=True, check=True).stdout.decode(errors="replace").splitlines()


def samples():
    raw = run_as(f"cat {DIR}/samples")
    rows = []
    for line in raw.splitlines():
        row = {"t": line.split()[0]}
        who = "phone"
        for m in re.finditer(r"\b(embed|chat)\b|(\w+): (\d+) kB", line):
            if m.group(1):
                who = m.group(1)
            else:
                row[f"{who}.{m.group(2)}"] = int(m.group(3)) // 1024
        rows.append(row)
    return rows


def memory(rows, tag):
    cols = ["t", "phone.MemAvailable"] + [f"{w}.{k}" for w in ("embed", "chat") for k in ("VmRSS", "RssAnon", "RssFile", "VmHWM")]
    (HERE / "results" / f"m6-embed-{tag}.csv").write_text("\n".join([",".join(cols)] + [",".join(str(r.get(c, "")) for c in cols) for r in rows]) + "\n")
    top = lambda k: max((r[k] for r in rows if k in r), default=None)
    return {"min_available_mib": min(r["phone.MemAvailable"] for r in rows if "phone.MemAvailable" in r), "first_available_mib": rows[0]["phone.MemAvailable"],
            **{f"{w}_{k}_max_mib": top(f"{w}.{k}") for w in ("embed", "chat") for k in ("VmRSS", "RssAnon", "RssFile", "VmHWM") if top(f"{w}.{k}")}}


def main():
    a = argparse.ArgumentParser()
    a.add_argument("phase", choices=["cold", "warm", "index"])
    a.add_argument("--chat", action="store_true")
    a.add_argument("--runs", type=int, default=20)
    a.add_argument("--groups", type=int, default=5)
    a.add_argument("--size", type=int, default=8, help="chunks in one group (warm)")
    a.add_argument("--minutes", type=float, default=10)
    a.add_argument("--threads", type=int, default=4)
    a.add_argument("--texts")
    a.add_argument("--screen-off", action="store_true", help="leave the screen as it is instead of keeping it on")
    a.add_argument("--extra", default="", help="more llama-server flags for the embedding server, after the app's")
    a.add_argument("--tag", default="", help="a name for a run with --extra")
    a = a.parse_args()
    texts = [json.loads(line) for line in open(a.texts)] if a.texts else []
    if "llama_server" in adb("shell", "ps -A -o NAME"):
        raise SystemExit("a model server is running on the phone (PLA is working); try later")
    lib = re.search(r"legacyNativeLibraryDir=(\S+)", adb("shell", "dumpsys", "package", PKG)).group(1) + "/arm64/libllama_server.so"
    chat_model = json.loads(run_as("cat PLA/settings.json"))["model_path"]
    for port in (EMBED_PORT, CHAT_PORT):
        adb("forward", f"tcp:{port}", f"tcp:{port}")
    done_all = threading.Event()
    if not a.screen_off:  # the phone clocks itself down with the screen off; a question is asked with it on
        threading.Thread(target=keep_awake, args=(done_all,), daemon=True).start()
        time.sleep(3)
    began = adb("shell", "date '+%m-%d %H:%M:%S.000'").strip()
    tag = f"{a.phase}{'-chat' if a.chat else ''}{f'-t{a.threads}' if a.threads != 4 else ''}{f'-{a.tag}' if a.tag else ''}"
    out = {"phase": tag, "at": time.strftime("%Y-%m-%d %H:%M"), "threads": a.threads, "extra": a.extra, "screen": "off" if a.screen_off else "on", "before": heat()}
    sampler = spawn(SAMPLER)
    chat = emb = None
    flags = EMBED_FLAGS.format(t=a.threads, port=EMBED_PORT) + " " + a.extra
    try:
        if a.chat:
            chat, out["chat_load_s"] = start("chat", lib, chat_model, CHAT_FLAGS.format(port=CHAT_PORT), CHAT_PORT)
            notes = "Bugün sabah erkenden kalktım ve kahvaltıdan sonra yürüyüşe çıktım. Öğleden sonra toplantı vardı, proje planını konuştuk. " * 95
            r, _ = post(CHAT_PORT, "/v1/chat/completions", {"messages": [{"role": "system", "content": notes}, {"role": "user", "content": "Yarın ne yapmam gerekiyor?"}], "max_tokens": 32, "cache_prompt": True})
            out["chat_prompt_tokens"] = r["timings"]["prompt_n"]
        if a.phase == "cold":
            res = {"file_cached": [], "file_evicted": []}
            for i in range(a.runs):
                kind = "file_evicted" if i % 2 else "file_cached"
                if i % 2:
                    assert "evict 0" in run_as(f"{DIR}/evict {MODEL}")
                emb, up = start("embed", lib, MODEL, flags, EMBED_PORT)
                res[kind].append(up + embed(question(i))[0])
                stop("embed", emb)
                emb = None
            out |= {k: stats(v) for k, v in res.items()} | {"both": stats(res["file_cached"] + res["file_evicted"])}
        else:
            emb, _ = start("embed", lib, MODEL, flags, EMBED_PORT)
            embed(question(0))
        if a.phase == "warm":
            out["question"] = stats([embed(question(i))[0] for i in range(a.runs)])
            n = a.size
            groups = [embed(texts[40 + i * n:40 + i * n + n]) for i in range(a.groups)]
            out["group_size"] = n
            out["chunks_per_s"] = round(n * len(groups) / sum(g[0] for g in groups), 2)
            out["tokens_per_chunk"] = round(sum(g[1] for g in groups) / n / len(groups))
            out["group_s"] = stats([g[0] for g in groups])
        if a.phase == "index":
            done, log, end = [], [], time.monotonic() + a.minutes * 60
            begin, halt = time.monotonic(), threading.Event()

            def watch():
                while not halt.is_set():
                    log.append({"s": round(time.monotonic() - begin), "chunks": 8 * len(done), **heat()})
                    print(json.dumps(log[-1]), flush=True)
                    halt.wait(15)

            w = threading.Thread(target=watch, daemon=True)
            w.start()
            i = 0
            while time.monotonic() < end:
                embed(texts[i:i + 8])
                done.append(time.monotonic() - begin)
                i = (i + 8) % (len(texts) - 8)
            halt.set()
            w.join()
            total = done[-1]
            rate = lambda lo, hi: round(8 * sum(lo <= d < hi for d in done) / (hi - lo), 2)
            out |= {"chunks": 8 * len(done), "first_2_min_per_s": rate(0, 120), "last_2_min_per_s": rate(total - 120, total), "whole_per_s": round(8 * len(done) / total, 2),
                    "max_thermal": max(r["thermal"] for r in log), "max_battery_c": max(r["battery_c"] for r in log), "max_skin_c": max(r["skin_c"] or 0 for r in log), "log": log}
    finally:
        for name, p in (("embed", emb), ("chat", chat)):
            if p:
                alive = p.poll() is None
                out[f"{name}_survived"] = alive
                stop(name, p)
        run_as(f"touch {DIR}/stop")
        sampler.wait(timeout=20)
        for port in (EMBED_PORT, CHAT_PORT):
            adb("forward", "--remove", f"tcp:{port}", check=False)
    out["memory"] = memory(samples(), tag)
    done_all.set()
    out["am_kill"] = [k.split("am_kill")[-1].split(":", 1)[-1].strip() for k in logcat("-b", "events", "-T", began) if "am_kill" in k]
    out["lmkd_kills"] = [k.split("lmkd", 1)[-1].strip()[:160] for k in logcat("-T", began, "-s", "lmkd:*", "lowmemorykiller:*") if "Kill '" in k]
    out["after"] = heat()
    with open(HERE / "results" / "m6-embed.jsonl", "a") as f:
        f.write(json.dumps(out, ensure_ascii=False) + "\n")
    print(json.dumps({k: v for k, v in out.items() if k != "log"}, ensure_ascii=False, indent=1))


if __name__ == "__main__":
    main()
