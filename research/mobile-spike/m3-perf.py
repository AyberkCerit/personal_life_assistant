"""M3 Task 3.11 (MH2, NFR-MOB-PERF-005, NFR-MOB-PWR-002): notes of ten blocks through the installed
PLA itself, in its foreground service with the screen off.

Usage: python3 m3-perf.py [notes] [blocks]   (default 21 notes of 10 blocks; the first is the warm-up)
Needs: the phone on USB, PLA installed as a debug build with a vault and the model, the screen
unlocked at the start, Playwright for Python (it speaks CDP to the app's WebView).

What it does:
1. stops PLA and copies its databases aside (they are put back at the end, with the test notes removed);
2. opens PLA, writes the notes into `m3-perf/` through the app's own commands and queues them;
3. sends PLA behind (HOME) and turns the screen off, so the worker asks for the foreground service;
4. every 2 s: which test notes are still queued (a copy of pla.db), the model process's RSS,
   the thermal status and the battery temperature;
5. when the background session ends (too warm, or its 10-minute limit), waits until the phone is
   cool and brings PLA to the front for a moment, as a user would, so the next session starts;
6. writes results/m3-perf-<time>.json: p50/p95 per note inside a session, the first note of each
   session (it includes the model start) apart. `--clean` puts back what a cut-short run left.
"""
import json
import re
import sqlite3
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from m3_common import ADB, CDP_PORT, HERE, PKG, adb, pct, restore, run_as, open_vault, snapshot

PROC = "libllama_server.so"
FOLDER = "m3-perf"
ARGS = [a for a in sys.argv[1:] if not a.startswith("--")]
NOTES = int(ARGS[0]) if ARGS else 21
BLOCKS = int(ARGS[1]) if len(ARGS) > 1 else 10
TIMEOUT_S = 60 * 60


def pid():
    return adb("shell", "pidof", PROC, check=False).strip().split()[:1]


def rss_kb():
    p = pid()
    if not p:
        return None, None
    s = adb("shell", f"cat /proc/{p[0]}/status", check=False)
    rss = re.search(r"VmRSS:\s+(\d+)", s)
    hwm = re.search(r"VmHWM:\s+(\d+)", s)
    return (int(rss.group(1)) if rss else None), (int(hwm.group(1)) if hwm else None)


def service_running():
    return "isForeground=true" in adb("shell", "dumpsys activity services " + PKG + "/.runtime.PlaRuntimeService", check=False)


def thermal():
    m = re.search(r"Thermal Status:\s*(\d+)", adb("shell", "dumpsys thermalservice", check=False))
    return int(m.group(1)) if m else None


def battery():
    s = adb("shell", "dumpsys battery", check=False)
    lvl = re.search(r"\blevel:\s*(\d+)", s)
    tmp = re.search(r"\btemperature:\s*(\d+)", s)
    return (int(lvl.group(1)) if lvl else None), (int(tmp.group(1)) / 10 if tmp else None)


def queued(db_dir, scratch):
    """Test notes still in the extraction queue, from a copy of the live database and its WAL."""
    for f in ("pla.db", "pla.db-wal"):
        data = subprocess.run([ADB, "exec-out", f"run-as {PKG} cat {db_dir}/{f}"], capture_output=True).stdout
        (scratch / f).write_bytes(data)
    (scratch / "pla.db-shm").unlink(missing_ok=True)
    con = sqlite3.connect(f"file:{scratch / 'pla.db'}?mode=ro", uri=True)
    try:
        return {r[0] for r in con.execute("SELECT note_path FROM extraction_queue WHERE note_path LIKE ?", (FOLDER + "/%",))}
    finally:
        con.close()


def blocks():
    rows = [json.loads(l) for l in (HERE.parent / "f1-model-eval/data/test.jsonl").read_text(encoding="utf-8").splitlines()]
    texts = [r["text"].replace("\n", " ") for r in rows]
    return [texts[(i * BLOCKS + j) % len(texts)] for i in range(NOTES) for j in range(BLOCKS)]


def clean():
    """Puts back what a run cut short left behind (`python3 m3-perf.py --clean`)."""
    db_dir, root = open_vault()
    if run_as("ls PLA/m3-backup", check=False).strip():
        restore(db_dir)
    run_as(f"rm -rf {root}/{FOLDER}", check=False)
    print("restored", db_dir, "and removed", f"{root}/{FOLDER}")


def main():
    from playwright.sync_api import sync_playwright

    root = open_vault()[1]
    db_dir = snapshot()
    print(f"vault database {db_dir}, vault {root}")
    adb("shell", "input", "keyevent", "KEYCODE_WAKEUP")
    adb("shell", "monkey", "-p", PKG, "-c", "android.intent.category.LAUNCHER", "1")
    time.sleep(6)
    app = adb("shell", "pidof", PKG).strip()
    adb("forward", f"tcp:{CDP_PORT}", f"localabstract:webview_devtools_remote_{app}")
    texts = blocks()
    samples, done_at, sessions = [], {}, []
    try:
        with sync_playwright() as p:
            page = p.chromium.connect_over_cdp(f"http://127.0.0.1:{CDP_PORT}").contexts[0].pages[0]
            invoke = "([c, a]) => window.__TAURI_INTERNALS__.invoke(c, a)"
            paths = []
            for i in range(NOTES):
                rel = f"{FOLDER}/n{i + 1:02d}.md"  # a new file: save_note without a hash creates it
                body = "\n\n".join(texts[i * BLOCKS:(i + 1) * BLOCKS]) + "\n"
                page.evaluate(invoke, ["save_note", {"path": rel, "text": body, "expectedHash": None}])
                paths.append(rel)
            for rel in paths:
                page.evaluate(invoke, ["queue_note", {"path": rel}])
        start = time.time()
        print(f"{NOTES} notes of {BLOCKS} blocks queued; PLA goes behind, screen off")
        adb("shell", "input", "keyevent", "KEYCODE_HOME")
        time.sleep(1)
        adb("shell", "input", "keyevent", "KEYCODE_SLEEP")
        with tempfile.TemporaryDirectory() as tmp:
            scratch = Path(tmp)
            left, seen, svc_seen = set(paths), set(), False
            while left and time.time() - start < TIMEOUT_S:
                now = time.time() - start
                try:
                    still = queued(db_dir, scratch)
                except sqlite3.DatabaseError:
                    still = left
                seen |= still
                # a note counts as done once it was seen queued and has left the queue
                for rel in (left & seen) - still:
                    done_at[rel] = now
                    left.discard(rel)
                rss, hwm = rss_kb()
                running = service_running()
                svc_seen = svc_seen or running
                if svc_seen and not running and left:
                    svc_seen = False
                    # the background session ended (too warm, or its 10-minute limit): the rest waits
                    # for PLA to come to the front (MOB-BG-006); wait until the phone cools, then do that
                    sessions.append({"ended_at": round(now, 1), "thermal": thermal()})
                    print(f"\n{now:6.0f} s  session ended; waiting until thermal status is NONE")
                    while thermal() not in (0, None) and time.time() - start < TIMEOUT_S:
                        time.sleep(15)
                    adb("shell", "input", "keyevent", "KEYCODE_WAKEUP")
                    adb("shell", "monkey", "-p", PKG, "-c", "android.intent.category.LAUNCHER", "1")
                    time.sleep(3)
                    adb("shell", "input", "keyevent", "KEYCODE_HOME")
                    time.sleep(1)
                    adb("shell", "input", "keyevent", "KEYCODE_SLEEP")
                    sessions.append({"resumed_at": round(time.time() - start, 1)})
                    continue
                lvl, temp = battery()
                samples.append({"t": round(now, 1), "queued": len(left), "rss_kb": rss, "hwm_kb": hwm, "thermal": thermal(), "battery": lvl, "temp_c": temp})
                print(f"\r{now:6.0f} s  left {len(left):2d}  rss {rss or 0:>8} kB  thermal {samples[-1]['thermal']}  {temp} °C", end="", flush=True)
                time.sleep(2)
        print()
    finally:
        adb("forward", "--remove", f"tcp:{CDP_PORT}", check=False)
        adb("shell", "input", "keyevent", "KEYCODE_WAKEUP")
        # put the databases back and take the test notes away
        restore(db_dir)
        run_as(f"rm -rf {root}/{FOLDER}", check=False)

    order = sorted(done_at.values())
    resumes = [x["resumed_at"] for x in sessions if "resumed_at" in x]
    starts = [0.0, *resumes]
    firsts, rest = [], []
    for prev, t in zip([0.0, *order], order):
        begin = max([x for x in starts if x <= t], default=0.0)
        if prev < begin:  # the first note of a session: includes the model start
            firsts.append(t - begin)
        else:
            rest.append(t - prev)
    per_note = rest
    therm = [s["thermal"] for s in samples if s["thermal"] is not None]
    peak = max([s["hwm_kb"] or 0 for s in samples] + [s["rss_kb"] or 0 for s in samples])
    result = {
        "notes": NOTES, "blocks": BLOCKS, "finished": len(done_at),
        "session_first_note_s": [round(x, 1) for x in firsts], "sessions": sessions, "p50_s": pct(rest, 0.5) if rest else None, "p95_s": pct(rest, 0.95) if rest else None,
        "max_s": max(rest) if rest else None, "total_s": order[-1] if order else None,
        "peak_rss_mb": round(peak / 1024), "max_thermal": max(therm) if therm else None,
        "battery_start": samples[0]["battery"] if samples else None, "battery_end": samples[-1]["battery"] if samples else None,
        "temp_max_c": max((s["temp_c"] or 0) for s in samples) if samples else None,
        "per_note_s": [round(x, 1) for x in per_note], "samples": samples,
    }
    out = HERE / "results" / f"m3-perf-{time.strftime('%Y%m%d-%H%M')}.json"
    out.parent.mkdir(exist_ok=True)
    out.write_text(json.dumps(result, indent=1), encoding="utf-8")
    print(json.dumps({k: v for k, v in result.items() if k not in ("samples", "per_note_s")}, indent=1))
    print(f"-> {out}")


if __name__ == "__main__":
    clean() if "--clean" in sys.argv else main()
