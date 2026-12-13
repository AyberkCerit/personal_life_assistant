"""M3 Task 3.11 step 4 (input of Task 3.12): time to first token of the assistant in the installed PLA.

Usage: python3 m3-assistant.py   (phone on USB, screen unlocked, PLA debug build with a vault and model)
One warm-up question (it includes the model start), then the questions below, each on a new topic.
A question counts as "with tools" when the turn called a tool. PLA's databases are put back after.
Output: results/m3-assistant-<time>.json
"""
import json
import time

from m3_common import ADB, CDP_PORT, HERE, PKG, adb, pct, restore, snapshot

WARM_UP = "Merhaba"
QUESTIONS = [
    "Bugün hangi görevlerim var?",
    "Bu hafta neler yapmam gerekiyor?",
    "Kısa bir not almanın en iyi yolu nedir?",
    "Pazartesi ne yapmıştım?",
    "Bir toplantıdan önce nasıl hazırlanırım, iki cümleyle anlatır mısın?",
]
TIMEOUT_MS = 300_000

# Listens to "qa-event" through Tauri's own event plugin, asks, and resolves with the timings.
ASK_JS = """async ([q, timeout]) => {
  const T = window.__TAURI_INTERNALS__;
  const t0 = performance.now();
  let first = null, tool = false, done = null, failed = null, tokens = 0;
  let finish;
  const over = new Promise(r => finish = r);
  const handler = T.transformCallback(e => {
    const p = e.payload || {};
    const kind = p.kind || p.type || Object.keys(p)[0];
    const body = p[kind] || p;
    if (/token/i.test(kind)) { tokens++; if (first === null) first = performance.now() - t0; }
    else if (/tool/i.test(kind)) tool = true;
    else if (/done/i.test(kind)) { done = performance.now() - t0; finish(); }
    else if (/failed/i.test(kind)) { failed = JSON.stringify(body); finish(); }
  });
  const id = await T.invoke('plugin:event|listen', {event: 'qa-event', target: {kind: 'Any'}, handler});
  await T.invoke('qa_ask', {question: q, newTopic: true});
  await Promise.race([over, new Promise(r => setTimeout(r, timeout))]);
  await T.invoke('plugin:event|unlisten', {event: 'qa-event', eventId: id});
  return {question: q, first_token_ms: first, done_ms: done, tool, tokens, failed};
}"""


def main():
    from playwright.sync_api import sync_playwright

    db_dir = snapshot()
    adb("shell", "input", "keyevent", "KEYCODE_WAKEUP")
    adb("shell", "monkey", "-p", PKG, "-c", "android.intent.category.LAUNCHER", "1")
    time.sleep(6)
    app = adb("shell", "pidof", PKG).strip()
    adb("forward", f"tcp:{CDP_PORT}", f"localabstract:webview_devtools_remote_{app}")
    runs = []
    try:
        with sync_playwright() as p:
            page = p.chromium.connect_over_cdp(f"http://127.0.0.1:{CDP_PORT}").contexts[0].pages[0]
            for q in [WARM_UP, *QUESTIONS]:
                r = page.evaluate(ASK_JS, [q, TIMEOUT_MS])
                runs.append(r)
                print(json.dumps(r, ensure_ascii=False))
    finally:
        adb("forward", "--remove", f"tcp:{CDP_PORT}", check=False)
        restore(db_dir)

    timed = [r for r in runs[1:] if r["first_token_ms"] is not None]
    groups = {"with_tools": [r for r in timed if r["tool"]], "without_tools": [r for r in timed if not r["tool"]]}
    result = {
        "warm_up": runs[0],
        **{f"{k}_ttft_p95_s": round(pct([r["first_token_ms"] for r in v], 0.95) / 1000, 1) if v else None for k, v in groups.items()},
        **{f"{k}_n": len(v) for k, v in groups.items()},
        "runs": runs,
    }
    out = HERE / "results" / f"m3-assistant-{time.strftime('%Y%m%d-%H%M')}.json"
    out.write_text(json.dumps(result, indent=1, ensure_ascii=False), encoding="utf-8")
    print(json.dumps({k: v for k, v in result.items() if k != "runs"}, indent=1, ensure_ascii=False))
    print(f"-> {out}")


if __name__ == "__main__":
    main()
