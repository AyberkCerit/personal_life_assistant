"""Does Android end PLA when it is left right after, or during, one question? (mobile M6)

Usage: python3 m6-leave.py <tag> --vault <folder on the phone> [--only after|during|edit]
  phone on USB, screen unlocked, PLA debug build with the chat model; the vault is opened through the app and
  stays open afterwards (put settings.json back yourself).
Android looks every five minutes at what the processes of apps behind have computed (ActivityManagerService,
checkExcessivePowerUsage). When it looked last is in `dumpsys activity processes`, so each case leaves PLA (home)
a few seconds before the next look instead of waiting for luck:
  after    one question, answered; leave; back in front one more question (what coming back costs)
  during   leave while the model works on the question; is the answer there on coming back?
  edit     one note edited; leave: the service still reads it, and the model ends with the service
Every case starts PLA anew. Output: results/m6-leave-<tag>.json
"""
import argparse
import importlib
import json
import re
import time

from m3_common import CDP_PORT, HERE, PKG, adb

ASK_JS = importlib.import_module("m3-assistant").ASK_JS
PERIOD = 300.0
QUESTION = "Bir toplantıdan önce nasıl hazırlanırım, iki cümleyle anlatır mısın?"
SECOND = "Kısa bir not almanın en iyi yolu nedir?"
LEAVE_BEFORE = 9.0  # as in the case seen on 2026-12-26 (dur=8937)


def seconds(text):
    """'+1d2h3m4s567ms' of TimeUtils.formatDuration."""
    unit = {"d": 86400, "h": 3600, "m": 60, "s": 1, "ms": 0.001}
    return sum(int(n) * unit[u] for n, u in re.findall(r"(\d+)(ms|[dhms])", text))


def until_look():
    """Seconds until Android looks again, on its own clock (SystemClock.uptimeMillis)."""
    last = seconds(re.search(r"mLastPowerCheckUptime=(\S+)", adb("shell", "dumpsys activity -a processes | grep mLastPowerCheckUptime")).group(1))
    now = int(re.search(r"Uptime: (\d+)", adb("shell", "dumpsys", "meminfo", "-s", PKG)).group(1)) / 1000
    return PERIOD - (now - last) % PERIOD


def pids():
    return {"pla": adb("shell", "pidof", PKG, check=False).strip(), "server": adb("shell", "pidof", "libllama_server.so", check=False).strip()}


def service():
    return "PlaRuntimeService" in adb("shell", "dumpsys", "activity", "services", PKG, check=False)


def wake():
    adb("shell", "input", "keyevent", "KEYCODE_WAKEUP")


def front():
    wake()
    adb("shell", "monkey", "-p", PKG, "-c", "android.intent.category.LAUNCHER", "1", check=False)


def page_of(p):
    pid = adb("shell", "pidof", PKG).strip()
    adb("forward", f"tcp:{CDP_PORT}", f"localabstract:webview_devtools_remote_{pid}")
    return p.chromium.connect_over_cdp(f"http://127.0.0.1:{CDP_PORT}").contexts[0].pages[0]


def call(page, name, args=None):
    return page.evaluate("([n, a]) => window.__TAURI_INTERNALS__.invoke(n, a)", [name, args or {}])


def wait_for_slot(need):
    """Waits until the next look is `need` seconds away (a cycle later when it is nearer)."""
    left = until_look()
    if left < need:
        left += PERIOD
    end = time.time() + left - need
    print(f"  next look in {left:.0f} s, starting in {left - need:.0f} s", flush=True)
    while time.time() < end:
        wake()
        time.sleep(min(10, max(0.1, end - time.time())))


def watch_behind(left_at, look_in):
    """Follows PLA behind until ten seconds after the look, or a minute after the service ended."""
    first, seen, server_gone, service_until = pids(), [], None, None
    while (t := time.time() - left_at) < look_in + 10 or (service_until and t - service_until < 10 and t < 240):
        now = pids()
        on = service()
        if on:
            service_until = t
        if server_gone is None and not now["server"]:
            server_gone = round(t, 1)
        seen.append({"t": round(t, 1), **{k: bool(v) for k, v in now.items()}, "service": on})
        if now["pla"] != first["pla"]:
            break
        time.sleep(0.4)
    return {"survived": pids()["pla"] == first["pla"], "server_gone_s": server_gone, "service_s": round(service_until, 1) if service_until else None, "seen": seen}


def main():
    from playwright.sync_api import sync_playwright

    a = argparse.ArgumentParser()
    a.add_argument("tag")
    a.add_argument("--vault", required=True)
    a.add_argument("--only")
    a = a.parse_args()
    out = {"tag": a.tag, "at": time.strftime("%Y-%m-%d %H:%M"), "leave_before_s": LEAVE_BEFORE, "cases": {}}
    path = HERE / "results" / f"m6-leave-{a.tag}.json"
    need = {"after": 95, "during": 60, "edit": 45}
    with sync_playwright() as p:
        for case in [a.only] if a.only else ["after", "during"]:
            print(case, flush=True)
            adb("shell", "am", "force-stop", PKG)
            front()
            time.sleep(6)
            page = page_of(p)
            call(page, "open_vault", {"path": a.vault})
            time.sleep(3)
            wait_for_slot(need[case])
            adb("logcat", "-c")
            r = {}
            if case == "after":
                r["question"] = page.evaluate(ASK_JS, [QUESTION, 200_000])
                left = until_look()
                r["answered_before_look_s"] = round(left, 1)
                if left < LEAVE_BEFORE:
                    print("  answered too late for this look", flush=True)
                time.sleep(max(0, left - LEAVE_BEFORE))
            elif case == "during":
                wait_for_slot(LEAVE_BEFORE + 15)
                call(page, "qa_ask", {"question": QUESTION, "newTopic": True})
                time.sleep(max(0, until_look() - LEAVE_BEFORE))
            else:
                rel = call(page, "create_note", {"folder": "notes", "title": f"Ayrılma {time.time():.0f}"})
                call(page, "save_note", {"path": rel, "text": "Yarın saat 10'da dişçi randevum var.\n", "expectedHash": call(page, "read_note", {"path": rel})["hash"]})
                call(page, "queue_note", {"path": rel})
                time.sleep(max(0, until_look() - LEAVE_BEFORE))
            look_in = until_look()
            left_at = time.time()
            adb("shell", "input", "keyevent", "KEYCODE_HOME")
            r |= {"look_after_s": round(look_in, 1), **watch_behind(left_at, look_in)}
            log = adb("logcat", "-d", "-b", "all")
            r["android_says"] = [x.strip()[:220] for x in log.splitlines() if re.search(r"[Ee]xcessive cpu", x)][:4]
            front()
            time.sleep(5)
            page = page_of(p)
            if case != "edit" and r["survived"]:
                turn = call(page, "qa_history")[-1]
                r["last_turn"] = {k: turn[k] for k in ("question", "status", "answer")}
                if case == "after":
                    r["back_again"] = page.evaluate(ASK_JS, [SECOND, 200_000])
            out["cases"][case] = r
            path.write_text(json.dumps(out, ensure_ascii=False, indent=1))
            print(json.dumps({k: v for k, v in r.items() if k != "seen"}, ensure_ascii=False), flush=True)
    adb("forward", "--remove", f"tcp:{CDP_PORT}", check=False)


if __name__ == "__main__":
    main()
