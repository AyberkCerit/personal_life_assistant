"""PLA's memory on the phone in four uses: idle, writing a note, talking to the assistant, note extraction.

Usage: python3 m3-ram.py [--only idle,write,assistant,extract]   (phone on USB, unlocked, on the charger,
PLA debug build with a vault and the model; Playwright for Python, which speaks CDP to the app's WebView)
`python3 m3-ram.py --clean` puts back what a cut-short run left.

Every second it reads Android's own numbers (`dumpsys meminfo <pid>`: TOTAL PSS and TOTAL RSS) for
PLA's three processes: the app (Rust core and the Android side), its WebView renderer (a separate,
isolated process) and the model (`libllama_server.so`, started by the app). PSS shares a page among
the processes that map it, so the three add up without counting a shared library twice; it includes
what zram swapped out (Android's TOTAL PSS does).

Before the run the open vault and PLA's databases are copied aside; between the uses and at the end
PLA is stopped and both are put back, so the test text, the test notes and the conversation go away.
Each use starts after the phone is cool (thermal status NONE).
Output: results/m3-ram-<time>.json
"""
import json
import re
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

from m3_common import ADB, CDP_PORT, HERE, PKG, adb, open_vault, run_as

MODEL = "libllama_server.so"
BACKUP = "files/m3-ram-backup"
FOLDER = "m3-ram"
IDLE_S = int(__import__("os").environ.get("IDLE_S", 120))
WRITE_S = 120
EXTRACT_NOTES, EXTRACT_BLOCKS = 3, 10
EXTRACT_MAX_S = 15 * 60
QUESTIONS = [  # the same as m3-assistant.py: a warm-up that starts the model, then five on new topics
    "Merhaba",
    "Bugün hangi görevlerim var?",
    "Bu hafta neler yapmam gerekiyor?",
    "Kısa bir not almanın en iyi yolu nedir?",
    "Pazartesi ne yapmıştım?",
    "Bir toplantıdan önce nasıl hazırlanırım, iki cümleyle anlatır mısın?",
]
WORDS = ("Bugün sabah erkenden kalktım ve kahvaltıdan sonra yürüyüşe çıktım. Öğleden sonra toplantı vardı, "
         "proje planını konuştuk ve yeni görevleri paylaştık. Akşam kitap okudum, yarın için alışveriş listesi "
         "hazırlamam gerekiyor. Haftaya doktor randevusu var, unutmamalıyım.").split()

# from m3-assistant.py: asks through Tauri and waits for the answer to finish
ASK_JS = """async ([q, timeout]) => {
  const T = window.__TAURI_INTERNALS__;
  const t0 = performance.now();
  let first = null, tool = false, done = null, failed = null;
  let finish;
  const over = new Promise(r => finish = r);
  const handler = T.transformCallback(e => {
    const p = e.payload || {};
    const kind = p.kind || p.type || Object.keys(p)[0];
    const body = p[kind] || p;
    if (/token/i.test(kind)) { if (first === null) first = performance.now() - t0; }
    else if (/tool/i.test(kind)) tool = true;
    else if (/done/i.test(kind)) { done = performance.now() - t0; finish(); }
    else if (/failed/i.test(kind)) { failed = JSON.stringify(body); finish(); }
  });
  const id = await T.invoke('plugin:event|listen', {event: 'qa-event', target: {kind: 'Any'}, handler});
  await T.invoke('qa_ask', {question: q, newTopic: true});
  await Promise.race([over, new Promise(r => setTimeout(r, timeout))]);
  await T.invoke('plugin:event|unlisten', {event: 'qa-event', eventId: id});
  return {question: q, first_token_ms: first, done_ms: done, tool, failed};
}"""
TAB_JS = "name => [...document.querySelectorAll('[role=tab]')].find(b => b.textContent.trim() === name).click()"
INVOKE_JS = "([c, a]) => window.__TAURI_INTERNALS__.invoke(c, a)"


# --- the phone's state ----------------------------------------------------------------------------

def backup():
    db_dir, root = open_vault()
    adb("shell", "am", "force-stop", PKG)
    run_as(f"rm -rf {BACKUP} && mkdir -p {BACKUP}/db && cp {db_dir}/pla.db* {db_dir}/cache.db* {BACKUP}/db/ && cp -a {root} {BACKUP}/vault")
    return db_dir, root


def put_back(db_dir, root, last=False):
    adb("shell", "am", "force-stop", PKG)
    run_as(f"rm -f {db_dir}/pla.db* {db_dir}/cache.db* && cp {BACKUP}/db/* {db_dir}/ && rm -rf {root} && cp -a {BACKUP}/vault {root}")
    if last:
        run_as(f"rm -rf {BACKUP}")


def clean():
    if not run_as(f"ls {BACKUP}", check=False).strip():
        sys.exit("nothing to put back")
    db_dir, root = open_vault()
    put_back(db_dir, root, last=True)
    print("put back", db_dir, "and", root)


def thermal():
    m = re.search(r"Thermal Status:\s*(\d+)", adb("shell", "dumpsys thermalservice", check=False))
    return int(m.group(1)) if m else None


def battery():
    s = adb("shell", "dumpsys battery", check=False)
    lvl = re.search(r"\blevel:\s*(\d+)", s)
    tmp = re.search(r"\btemperature:\s*(\d+)", s)
    return (int(lvl.group(1)) if lvl else None), (int(tmp.group(1)) / 10 if tmp else None)


def cool():
    t0 = time.time()
    while thermal() not in (0, None) and time.time() - t0 < 20 * 60:
        time.sleep(15)


# --- sampling -------------------------------------------------------------------------------------

def renderer_pid(app_pid):
    """PLA's WebView renderer: the isolated process whose user is PLA's (…/u0a<id>i<n>)."""
    uid = re.search(r"/u0a(\d+)\}", adb("shell", "dumpsys activity processes " + PKG, check=False))
    if not uid:
        return None
    m = re.search(r"\{\w+ (\d+):com\.google\.android\.webview:sandboxed_process\S*/u0a" + uid.group(1) + r"i\d+\}",
                  adb("shell", "dumpsys activity processes", check=False))
    return m.group(1) if m else None


SAMPLE_SH = (
    "A=$(pidof " + PKG + "); L=$(pidof " + MODEL + "); "
    "for x in app:$A web:$W model:$L; do p=${x#*:}; [ -n \"$p\" ] && echo \"${x%%:*} $(dumpsys meminfo $p | grep 'TOTAL PSS')\"; done; "
    "grep MemAvailable /proc/meminfo; [ -n \"$L\" ] && grep -E 'VmRSS|VmHWM' /proc/$L/status"
)


class Sampler(threading.Thread):
    def __init__(self):
        super().__init__(daemon=True)
        self.samples, self.phase, self.web, self.stop = [], None, None, False
        self.t0 = time.time()

    def run(self):
        while not self.stop:
            tick = time.time()
            ph = self.phase
            if ph:
                self.sample(ph)
            time.sleep(max(0.0, 1.0 - (time.time() - tick)))

    def sample(self, phase):
        out = adb("shell", "W=" + (self.web or "") + "; " + SAMPLE_SH, check=False)
        s = {"t": round(time.time() - self.t0, 1), "phase": phase}
        for name, pss, rss in re.findall(r"^(app|web|model) .*?TOTAL PSS:\s+(\d+).*?TOTAL RSS:\s+(\d+)", out, re.M):
            s[f"{name}_pss_kb"], s[f"{name}_rss_kb"] = int(pss), int(rss)
        for key, pat in (("mem_available_kb", r"MemAvailable:\s+(\d+)"), ("model_vmrss_kb", r"VmRSS:\s+(\d+)"), ("model_vmhwm_kb", r"VmHWM:\s+(\d+)")):
            m = re.search(pat, out)
            if m:
                s[key] = int(m.group(1))
        if "app_pss_kb" in s and "web_pss_kb" not in s:  # the renderer came (again): find it
            self.web = renderer_pid(None)
        self.samples.append(s)
        total = sum(s.get(f"{n}_pss_kb", 0) for n in ("app", "web", "model"))
        print(f"\r{s['t']:7.0f} s  {phase:14s}  app {s.get('app_pss_kb', 0) // 1024:5d}  web {s.get('web_pss_kb', 0) // 1024:5d}"
              f"  model {s.get('model_pss_kb', 0) // 1024:5d}  total {total // 1024:5d} MB", end="", flush=True)


# --- the four uses --------------------------------------------------------------------------------

def start_app(p, tab):
    adb("shell", "input", "keyevent", "KEYCODE_WAKEUP")
    adb("shell", "monkey", "-p", PKG, "-c", "android.intent.category.LAUNCHER", "1")
    time.sleep(6)
    app = adb("shell", "pidof", PKG).strip()
    adb("forward", f"tcp:{CDP_PORT}", f"localabstract:webview_devtools_remote_{app}")
    page = p.chromium.connect_over_cdp(f"http://127.0.0.1:{CDP_PORT}").contexts[0].pages[0]
    page.evaluate(TAB_JS, tab)
    time.sleep(2)
    return page, renderer_pid(app)


def idle(page, mark):
    mark("idle")
    time.sleep(IDLE_S)
    return {}


def write(page, mark):
    """Types into today's note at the end, about two words a second, a new line now and then."""
    page.evaluate("() => document.querySelector('.cm-content').focus()")
    page.keyboard.press("Control+End")
    page.keyboard.press("Enter")
    mark("write")
    t0, n = time.time(), 0
    while time.time() - t0 < WRITE_S:
        page.keyboard.insert_text(WORDS[n % len(WORDS)] + " ")
        n += 1
        if n % 15 == 0:
            page.keyboard.press("Enter")
        time.sleep(0.45)
    return {"words": n}


def assistant(page, mark):
    mark("assistant")
    runs = []
    for i, q in enumerate(QUESTIONS):
        r = page.evaluate(ASK_JS, [q, 300_000])
        runs.append(r)
        if i == 0:
            mark("assistant_warm")  # the model is up: the questions after the warm-up
    time.sleep(5)
    return {"questions": runs}


def blocks():
    rows = [json.loads(l) for l in (HERE.parent / "f1-model-eval/data/test.jsonl").read_text(encoding="utf-8").splitlines()]
    texts = [r["text"].replace("\n", " ") for r in rows]
    return [texts[(i * EXTRACT_BLOCKS + j) % len(texts)] for i in range(EXTRACT_NOTES) for j in range(EXTRACT_BLOCKS)]


def queued(db_dir, scratch):
    for f in ("pla.db", "pla.db-wal"):
        data = subprocess.run([ADB, "exec-out", f"run-as {PKG} cat {db_dir}/{f}"], capture_output=True).stdout
        (scratch / f).write_bytes(data)
    (scratch / "pla.db-shm").unlink(missing_ok=True)
    con = sqlite3.connect(f"file:{scratch / 'pla.db'}?mode=ro", uri=True)
    try:
        return {r[0] for r in con.execute("SELECT note_path FROM extraction_queue WHERE note_path LIKE ?", (FOLDER + "/%",))}
    finally:
        con.close()


def extract(page, mark, db_dir):
    """Three notes of ten blocks queued with PLA in front and the screen on, until the queue is empty."""
    texts, paths = blocks(), []
    for i in range(EXTRACT_NOTES):
        rel = f"{FOLDER}/n{i + 1:02d}.md"
        page.evaluate(INVOKE_JS, ["save_note", {"path": rel, "text": "\n\n".join(texts[i * EXTRACT_BLOCKS:(i + 1) * EXTRACT_BLOCKS]) + "\n", "expectedHash": None}])
        paths.append(rel)
    mark("extract")
    for rel in paths:
        page.evaluate(INVOKE_JS, ["queue_note", {"path": rel}])
    t0, seen, done = time.time(), set(), {}
    with tempfile.TemporaryDirectory() as tmp:
        while len(done) < len(paths) and time.time() - t0 < EXTRACT_MAX_S:
            time.sleep(5)
            try:
                still = queued(db_dir, Path(tmp))
            except sqlite3.DatabaseError:
                continue
            seen |= still
            for rel in (set(paths) & seen) - still - set(done):
                done[rel] = round(time.time() - t0, 1)
    time.sleep(5)
    return {"notes": EXTRACT_NOTES, "blocks": EXTRACT_BLOCKS, "done_at_s": done}


# --- summary --------------------------------------------------------------------------------------

def stats(xs):
    return {"min_mb": round(min(xs) / 1024), "avg_mb": round(sum(xs) / len(xs) / 1024), "max_mb": round(max(xs) / 1024)} if xs else None


def summary(samples):
    out = {}
    phases = dict.fromkeys(s["phase"] for s in samples if s["phase"] != "assistant_warm")
    phases["assistant_warm"] = None
    for ph in phases:
        rows = [s for s in samples if s["phase"] == ph or (ph == "assistant" and s["phase"] == "assistant_warm")]
        rows = [s for s in rows if "app_pss_kb" in s]
        if not rows:
            continue
        tot = [sum(s.get(f"{n}_pss_kb", 0) for n in ("app", "web", "model")) for s in rows]
        out[ph] = {
            "n": len(rows),
            "model_seen": sum("model_pss_kb" in s for s in rows),
            "total_pss": stats(tot),
            **{f"{n}_pss": stats([s[f"{n}_pss_kb"] for s in rows if f"{n}_pss_kb" in s]) for n in ("app", "web", "model")},
            "total_rss": stats([sum(s.get(f"{n}_rss_kb", 0) for n in ("app", "web", "model")) for s in rows]),
            "model_vmhwm_mb": round(max([s.get("model_vmhwm_kb", 0) for s in rows], default=0) / 1024),
            "mem_available": stats([s["mem_available_kb"] for s in rows if "mem_available_kb" in s]),
        }
    return out


def main():
    from playwright.sync_api import sync_playwright

    only = next((a.split("=", 1)[1].split(",") for a in sys.argv[1:] if a.startswith("--only=")), ["idle", "write", "assistant", "extract"])
    stay = adb("shell", "settings", "get", "global", "stay_on_while_plugged_in").strip()
    db_dir, root = backup()
    print(f"vault {root} and database {db_dir} copied aside")
    adb("shell", "settings", "put", "global", "stay_on_while_plugged_in", "7")
    sampler = Sampler()
    sampler.start()
    info, conditions = {}, {}

    def mark(ph):
        sampler.phase = ph

    try:
        with sync_playwright() as p:
            plan = [("idle", "Bugün", idle), ("write", "Bugün", write), ("assistant", "Asistan", assistant), ("extract", "Bugün", extract)]
            last = None
            for name, tab, fn in plan:
                if name not in only:
                    continue
                if not (name == "write" and last == "idle"):  # writing goes on in the idle session
                    put_back(db_dir, root)
                    cool()
                    lvl, temp = battery()
                    conditions[name] = {"thermal": thermal(), "battery": lvl, "temp_c": temp}
                    page, sampler.web = start_app(p, tab)
                    time.sleep(15 if name == "idle" else 0)
                print(f"\n{name}")
                info[name] = fn(page, mark, db_dir) if name == "extract" else fn(page, mark)
                sampler.phase = None
                last = name
    finally:
        sampler.stop = True
        sampler.join(timeout=5)
        adb("forward", "--remove", f"tcp:{CDP_PORT}", check=False)
        adb("shell", "settings", "put", "global", "stay_on_while_plugged_in", stay)
        put_back(db_dir, root, last=True)
        print("\nput back the vault and the databases")

    result = {"summary": summary(sampler.samples), "conditions": conditions, "info": info, "samples": sampler.samples}
    out = HERE / "results" / f"m3-ram-{time.strftime('%Y%m%d-%H%M')}.json"
    out.write_text(json.dumps(result, indent=1, ensure_ascii=False), encoding="utf-8")
    print(json.dumps(result["summary"], indent=1))
    print(f"-> {out}")


if __name__ == "__main__":
    clean() if "--clean" in sys.argv else main()
