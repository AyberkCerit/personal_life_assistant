"""Takes the Play store screenshots from a phone over adb (mobile M4).

    python3 store/play/screenshots.py --lang tr            # every screen, asks before each one
    python3 store/play/screenshots.py --lang en today tasks

Needs Pillow, adb (PATH, $ANDROID_HOME or ~/Android/Sdk) and one phone with USB debugging.
Open PLA on a vault made for the screenshots: whatever is on the screen ends up in a public store
page. The script never opens, writes or clears app data; it waits while you go to each screen, and
puts the status bar in Android's demo mode (12:00, full battery, no notifications) until it ends.

Play takes PNG without alpha, 320 to 3840 px, the long side at most 2.3 times the short one;
at least 1080 px wide and four of them to be promoted.
"""
import argparse
import io
import os
import shutil
import subprocess
import sys
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
SCREENS = ["today", "notes", "tasks", "metrics", "assistant"]
DEMO = "com.android.systemui.demo"


def problems(width: int, height: int) -> list[str]:
    short, long = sorted((width, height))
    found = []
    if short < 320 or long > 3840:
        found.append(f"{width}x{height}: each side must be 320 to 3840 px")
    if long > 2.3 * short:
        found.append(f"{width}x{height}: the long side is more than 2.3 times the short one")
    return found


def find_adb() -> str:
    sdk = Path(os.environ.get("ANDROID_HOME") or Path.home() / "Android/Sdk")
    found = shutil.which("adb") or shutil.which("adb", path=str(sdk / "platform-tools"))
    if not found:
        sys.exit("adb not found: put it on PATH or set ANDROID_HOME")
    return found


class Phone:
    def __init__(self, adb: str, serial: str | None):
        self.base = [adb, *(["-s", serial] if serial else [])]

    def run(self, *args: str) -> bytes:
        done = subprocess.run([*self.base, *args], capture_output=True)
        if done.returncode != 0:
            sys.exit(f"adb {' '.join(args)}: {done.stderr.decode(errors='replace').strip()}")
        return done.stdout

    def demo(self, command: str, *extras: str) -> None:
        self.run("shell", "am", "broadcast", "-a", DEMO, "-e", "command", command, *extras)

    def capture(self) -> Image.Image:
        return Image.open(io.BytesIO(self.run("exec-out", "screencap", "-p"))).convert("RGB")


def main() -> None:
    parser = argparse.ArgumentParser(description="Play store screenshots from a phone")
    parser.add_argument("screens", nargs="*", metavar="SCREEN", help=f"default: {' '.join(SCREENS)}")
    parser.add_argument("--lang", choices=["tr", "en"], required=True, help="the language PLA shows now")
    parser.add_argument("--serial", help="which phone, when several are connected")
    args = parser.parse_args()
    unknown = [s for s in args.screens if s not in SCREENS]
    if unknown:
        parser.error(f"unknown screen: {', '.join(unknown)} (choose from {', '.join(SCREENS)})")

    phone = Phone(find_adb(), args.serial)
    phone.run("get-state")
    out = HERE / "screenshots" / args.lang
    out.mkdir(parents=True, exist_ok=True)
    allowed = phone.run("shell", "settings", "get", "global", "sysui_demo_allowed").decode().strip()
    failed = False
    try:
        phone.run("shell", "settings", "put", "global", "sysui_demo_allowed", "1")
        phone.demo("enter")
        phone.demo("clock", "-e", "hhmm", "1200")
        phone.demo("battery", "-e", "level", "100", "-e", "plugged", "false")
        phone.demo("notifications", "-e", "visible", "false")
        for screen in args.screens or SCREENS:
            input(f"Open the {screen} screen in PLA ({args.lang}), then press Enter: ")
            image = phone.capture()
            bad = problems(*image.size)
            for problem in bad:
                print(f"  {problem}; not saved", file=sys.stderr)
            if bad:
                failed = True
                continue
            path = out / f"{SCREENS.index(screen) + 1}-{screen}.png"
            image.save(path, optimize=True)
            print(f"  {path} ({image.width}x{image.height})")
    finally:
        phone.demo("exit")
        if allowed in ("", "null"):
            phone.run("shell", "settings", "delete", "global", "sysui_demo_allowed")
        else:
            phone.run("shell", "settings", "put", "global", "sysui_demo_allowed", allowed)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
