"""Semantic search in the installed PLA (mobile M6 Task 6.7): paraphrased questions to the assistant, on a synthetic vault.

Usage: python3 m6-semantic.py <tag> --vault <folder on the phone> [--index] [--m3]
  phone on USB, screen unlocked, PLA debug build with the chat model; the vault is opened through the app and
  stays open afterwards (put settings.json back yourself). --m3 asks the questions of m3-assistant.py instead
  (three of them need no tool), to compare the first token with its limits. --index waits until every chunk has its vector.
The questions and the notes are `paraphrase` cases of crates/pla-core/tests/retrieval/vault.json. "found" says whether
the tool results or the answer hold the fact. Output: results/m6-semantic-<tag>.json
"""
import argparse
import importlib
import json
import subprocess
import threading
import time

from m3_common import CDP_PORT, HERE, PKG, adb, pct

M3 = importlib.import_module("m3-assistant")
ASK_JS = M3.ASK_JS.replace("return {question: q,", "return {last: window.__plaLast, question: q,").replace(
    "{ done = performance", "{ window.__plaLast = p; done = performance")
CASES = ["para-hayvan", "para-curuk", "para-araba-tamir", "para-kalorifer", "para-yurt-disi", "para-maas"]
WATCH = 'M=$(grep MemAvailable /proc/meminfo | tr -dc 0-9); L=""; for p in $(pidof libllama_server.so); do if grep -q embeddings /proc/$p/cmdline; then L="$L embed"; else L="$L chat"; fi; done; echo $M $L'


def main():
    from playwright.sync_api import sync_playwright

    a = argparse.ArgumentParser()
    a.add_argument("tag")
    a.add_argument("--vault", required=True)
    a.add_argument("--index", action="store_true")
    a.add_argument("--m3", action="store_true")
    a = a.parse_args()
    cases = {c["id"]: c for c in json.loads((HERE / "../../crates/pla-core/tests/retrieval/vault.json").read_text())["cases"]}
    adb("shell", "input", "keyevent", "KEYCODE_WAKEUP")
    adb("shell", "monkey", "-p", PKG, "-c", "android.intent.category.LAUNCHER", "1")
    time.sleep(6)
    adb("forward", f"tcp:{CDP_PORT}", f"localabstract:webview_devtools_remote_{adb('shell', 'pidof', PKG).strip()}")
    seen, over = [], threading.Event()

    def watch():
        while not over.is_set():
            adb("shell", "input", "keyevent", "KEYCODE_WAKEUP", check=False) if len(seen) % 40 == 0 else None
            line = subprocess.run(["true"]) and adb("shell", f"run-as {PKG} sh -c '{WATCH}'", check=False).split()
            if line:
                seen.append({"t": round(time.time(), 1), "available_mib": int(line[0]) // 1024, "servers": line[1:]})
            over.wait(0.25)

    threading.Thread(target=watch, daemon=True).start()
    out = {"tag": a.tag, "at": time.strftime("%Y-%m-%d %H:%M"), "vault": a.vault}
    try:
        with sync_playwright() as p:
            page = p.chromium.connect_over_cdp(f"http://127.0.0.1:{CDP_PORT}").contexts[0].pages[0]
            call = lambda name, args=None: page.evaluate("([n, a]) => window.__TAURI_INTERNALS__.invoke(n, a)", [name, args or {}])
            call("open_vault", {"path": a.vault})
            time.sleep(4)
            out["memory_status"] = {k: v for k, v in call("memory_status").items() if k in ("available", "installed", "pending", "total")}
            print(out["memory_status"], flush=True)
            if a.index:
                t, began, last = time.time(), None, None
                while (s := call("memory_status"))["pending"] > 0 and time.time() - t < 900:
                    if began is None and s["pending"] < s["total"]:
                        began = time.time()
                    if s["pending"] != last:
                        last = s["pending"]
                    time.sleep(3)
                out["index"] = {"waited_s": round((began or time.time()) - t), "took_s": round(time.time() - (began or t)), "chunks": s["total"], "left": s["pending"]}
                print(out["index"], flush=True)
            call("qa_warm")
            time.sleep(1)
            runs = []
            for c in ["Merhaba", *(M3.QUESTIONS if a.m3 else CASES)]:
                case = cases.get(c)
                t = time.time()
                r = page.evaluate(ASK_JS, [case["q"] if case else c, 300_000])
                text = json.dumps(r.pop("last"), ensure_ascii=False)
                r["found"] = bool(case) and all(f.lower() in text.lower() for f in case["facts"])
                during = [x for x in seen if x["t"] >= t]
                r["min_available_mib"] = min((x["available_mib"] for x in during), default=None)
                r["embed_seen"] = any("embed" in x["servers"] for x in during)
                r["both_seen"] = any(len(x["servers"]) > 1 for x in during)
                r["answer"] = json.loads(text).get("turn", {}).get("answer") if text != "null" else None
                runs.append(r)
                print(json.dumps(r, ensure_ascii=False)[:400], flush=True)
    finally:
        over.set()
        adb("forward", "--remove", f"tcp:{CDP_PORT}", check=False)
    asked = [r for r in runs[1:] if r["first_token_ms"]]
    out |= {"found": sum(r["found"] for r in asked), "of": len(asked), "first_token_p95_s": round(pct([r["first_token_ms"] for r in asked], 0.95) / 1000, 1),
            "first_token_p50_s": round(pct([r["first_token_ms"] for r in asked], 0.5) / 1000, 1), "min_available_mib": min(x["available_mib"] for x in seen), "runs": runs}
    for tool in (True, False):
        ms = [r["first_token_ms"] for r in asked if r["tool"] == tool]
        out[f"first_token_p95_s_{'with' if tool else 'without'}_tool"] = round(pct(ms, 0.95) / 1000, 1) if ms else None
    (HERE / "results" / f"m6-semantic-{a.tag}.json").write_text(json.dumps(out, ensure_ascii=False, indent=1))
    print(json.dumps({k: v for k, v in out.items() if k != "runs"}, ensure_ascii=False))


if __name__ == "__main__":
    main()
