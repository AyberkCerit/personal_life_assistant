"""Takes the Play store screenshots from a phone over adb (mobile M4).

    python3 store/play/screenshots.py --lang tr            # every screen, asks before each one
    python3 store/play/screenshots.py --lang en today tasks

Needs Pillow, adb (PATH, $ANDROID_HOME or ~/Android/Sdk) and one phone with USB debugging.
Open PLA on a vault made for the screenshots: whatever is on the screen ends up in a public store
page. The script never opens, writes or clears app data; it waits while you go to each screen, and
crops the status bar off (clock, battery and notification icons would date the picture; Samsung's
One UI ignores Android's status bar demo mode, so cropping is the one way that works everywhere).

Play takes PNG without alpha, 320 to 3840 px, the long side at most 2.3 times the short one;
at least 1080 px wide and four of them to be promoted.
"""
import argparse
import io
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

from PIL import Image

HERE = Path(__file__).resolve().parent
SCREENS = ["today", "notes", "tasks", "metrics", "assistant"]


def problems(width: int, height: int) -> list[str]:
    short, long = sorted((width, height))
    found = []
    if short < 320 or long > 3840:
        found.append(f"{width}x{height}: each side must be 320 to 3840 px")
    if long > 2.3 * short:
        found.append(f"{width}x{height}: the long side is more than 2.3 times the short one")
    return found


def status_bar_height(window_dump: str) -> int:
    """The status bar's bottom edge in pixels, from `dumpsys window`; 0 if it is hidden or absent."""
    found = re.search(r"type=statusBars frame=\[\d+,\d+\]\[\d+,(\d+)\] visible=true", window_dump)
    return int(found.group(1)) if found else 0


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
        # adb shell reads stdin; without DEVNULL it swallows the Enter meant for input()
        done = subprocess.run([*self.base, *args], capture_output=True, stdin=subprocess.DEVNULL)
        if done.returncode != 0:
            sys.exit(f"adb {' '.join(args)}: {done.stderr.decode(errors='replace').strip()}")
        return done.stdout

    def capture(self, keep_status_bar: bool) -> Image.Image:
        image = Image.open(io.BytesIO(self.run("exec-out", "screencap", "-p"))).convert("RGB")
        top = 0 if keep_status_bar else status_bar_height(self.run("shell", "dumpsys", "window").decode(errors="replace"))
        return image.crop((0, top, image.width, image.height)) if top else image


def main() -> None:
    parser = argparse.ArgumentParser(description="Play store screenshots from a phone")
    parser.add_argument("screens", nargs="*", metavar="SCREEN", help=f"default: {' '.join(SCREENS)}")
    parser.add_argument("--lang", choices=["tr", "en"], required=True, help="the language PLA shows now")
    parser.add_argument("--serial", help="which phone, when several are connected")
    parser.add_argument("--keep-status-bar", action="store_true", help="do not crop the status bar off")
    args = parser.parse_args()
    unknown = [s for s in args.screens if s not in SCREENS]
    if unknown:
        parser.error(f"unknown screen: {', '.join(unknown)} (choose from {', '.join(SCREENS)})")

    phone = Phone(find_adb(), args.serial)
    phone.run("get-state")
    out = HERE / "screenshots" / args.lang
    out.mkdir(parents=True, exist_ok=True)
    failed = False
    for screen in args.screens or SCREENS:
        input(f"Open the {screen} screen in PLA ({args.lang}), then press Enter: ")
        image = phone.capture(args.keep_status_bar)
        bad = problems(*image.size)
        for problem in bad:
            print(f"  {problem}; not saved", file=sys.stderr)
        if bad:
            failed = True
            continue
        path = out / f"{SCREENS.index(screen) + 1}-{screen}.png"
        image.save(path, optimize=True)
        print(f"  {path} ({image.width}x{image.height})")
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
