"""Does Android end PLA when it is left right after, or during, one question? (mobile M6)

Usage: python3 m6-leave.py <tag> --vault <folder on the phone> [--only after|during|edit|stay]
  phone on USB, screen unlocked, PLA debug build with the chat model; the vault is opened through the app and
  stays open afterwards (put settings.json back yourself).
Android looks every five minutes at what the processes of apps behind have computed (ActivityManagerService,
checkExcessivePowerUsage). When it looked last is in `dumpsys activity processes`, so each case leaves PLA (home)
a few seconds before the next look instead of waiting for luck:
  after    one question, answered; leave; back in front one more question (what coming back costs)
  during   leave while the model works on the question; is the answer there on coming back?
  edit     one note edited; leave: the service still reads it, and the model ends with the service (use a vault
           with few notes: they are read first)
  stay     two questions without leaving: what the second one costs then
Every case starts PLA anew; all but edit pause background AI (in settings.json too). Output: results/m6-leave-<tag>.json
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
LEAVE_BEFORE = {"after": 9.0, "during": 40.0, "edit": 9.0}  # 9 s: the case seen on 2026-12-26 (dur=8937)


def seconds(text):
    """'+1d2h3m4s567ms' of TimeUtils.formatDuration."""
    unit = {"d": 86400, "h": 3600, "m": 60, "s": 1, "ms": 0.001}
    return sum(int(n) * unit[u] for n, u in re.findall(r"(\d+)(ms|[dhms])", text))


_asleep = None  # /proc/uptime minus SystemClock.uptimeMillis: the phone does not sleep while this runs


def until_look():
    """Seconds until Android looks again. `dumpsys meminfo` gives its clock but also makes Android take a CPU
    sample, from which it counts, so that is asked once, before the model runs."""
    global _asleep
    boot = lambda: float(adb("shell", "cat", "/proc/uptime").split()[0])
    if _asleep is None:
        _asleep = boot() - int(re.search(r"Uptime: (\d+)", adb("shell", "dumpsys", "meminfo", "-s", PKG)).group(1)) / 1000
    last = seconds(re.search(r"mLastPowerCheckUptime=(\S+)", adb("shell", "dumpsys activity -a processes | grep mLastPowerCheckUptime")).group(1))
    return PERIOD - (boot() - _asleep - last) % PERIOD


def counted():
    """CPU seconds Android counts against PLA's servers: since it first saw each, or its last look while behind."""
    dump = adb("shell", "dumpsys activity -a processes | grep -A2 'PhantomProcessRecord.*libllama_server'", check=False)
    return [round(seconds(x), 1) for x in re.findall(r"timeUsed=(\S+)", dump)]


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
        seen.append({"t": round(t, 1), **{k: bool(v) for k, v in now.items()}, "service": on, "counted_s": counted()})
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
    a.add_argument("--any-time", action="store_true", help="during: do not wait for Android's next look")
    a = a.parse_args()
    out = {"tag": a.tag, "at": time.strftime("%Y-%m-%d %H:%M"), "cases": {}}
    path = HERE / "results" / f"m6-leave-{a.tag}.json"
    need = {"after": 150, "during": 70, "edit": 45}
    with sync_playwright() as p:
        for case in [a.only] if a.only else ["after", "during"]:
            print(case, flush=True)
            adb("shell", "am", "force-stop", PKG)
            front()
            time.sleep(6)
            page = page_of(p)
            call(page, "open_vault", {"path": a.vault})
            # paused: no notes read and none indexed meanwhile, so the model's CPU time is the question's alone
            call(page, "set_paused", {"paused": case != "edit"})
            time.sleep(3)
            if case == "edit":
                while (s := call(page, "worker_status"))["queued"] or s["busy"]:
                    wake()
                    time.sleep(2)
            if case == "stay":
                r = {"question": page.evaluate(ASK_JS, [QUESTION, 200_000]), "again": page.evaluate(ASK_JS, [SECOND, 200_000])}
                out["cases"][case] = r
                path.write_text(json.dumps(out, ensure_ascii=False, indent=1))
                print(json.dumps(r, ensure_ascii=False), flush=True)
                continue
            if not a.any_time:
                wait_for_slot(need[case])
            adb("logcat", "-b", "all", "-c", check=False)
            r, before = {}, LEAVE_BEFORE[case]
            if case == "after":
                r["question"] = page.evaluate(ASK_JS, [QUESTION, 200_000])
                left = until_look()
                r["answered_before_look_s"] = round(left, 1)
                if left < before:
                    print("  answered too late for this look", flush=True)
                time.sleep(max(0, left - before))
            elif case == "during":
                if not a.any_time:
                    wait_for_slot(before + 15)
                call(page, "qa_ask", {"question": QUESTION, "newTopic": True})
                time.sleep(15 if a.any_time else max(0, until_look() - before))
                # Android counts from its first CPU sample of the server; other apps cause those now and then,
                # here it is asked for, so that the case does not depend on it
                adb("shell", "dumpsys", "meminfo", "no.such.process", check=False)
            else:
                rel = call(page, "create_note", {"folder": "notes", "title": f"Ayrılma {time.time():.0f}"})
                call(page, "save_note", {"path": rel, "text": "Yarın saat 10'da dişçi randevum var.\n", "expectedHash": call(page, "read_note", {"path": rel})["hash"]})
                call(page, "queue_note", {"path": rel})
                time.sleep(max(0, until_look() - before))
            # an attached Playwright keeps the page "visible" behind too, and PLA would not learn that it was left
            page.context.browser.close()
            r["counted_before_leaving_s"] = counted()
            look_in = 5 if a.any_time else until_look()
            left_at = time.time()
            adb("shell", "input", "keyevent", "KEYCODE_HOME")
            r |= {"look_after_s": round(look_in, 1), **watch_behind(left_at, look_in)}
            log = adb("logcat", "-d", "-b", "main,system", check=False)
            r["android_says"] = [x.strip()[:220] for x in log.splitlines() if re.search(r"Killing.*[Ee]xcessive cpu", x)][:4]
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
