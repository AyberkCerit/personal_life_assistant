"""Shared by the M3 measurement scripts (m3-perf.py, m3-assistant.py): adb, the app's databases."""
import json
import os
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).parent
ADB = os.environ.get("ADB", str(Path.home() / "Android/Sdk/platform-tools/adb"))
PKG = "dev.ayberkcerit.pla"
CDP_PORT = 9333


def adb(*args, check=True):
    return subprocess.run([ADB, *args], capture_output=True, text=True, check=check).stdout


def run_as(cmd, check=True):
    return adb("shell", f"run-as {PKG} sh -c '{cmd}'", check=check)


def _same(a, b):
    return a.replace("/data/user/0/", "/data/data/").rstrip("/") == b.replace("/data/user/0/", "/data/data/").rstrip("/")


def open_vault():
    """(database folder, vault root) of the vault PLA has open (settings.json `vault_path`)."""
    want = json.loads(run_as("cat PLA/settings.json"))["vault_path"]
    for d in run_as("ls -d PLA/vaults/*/").split():
        root = run_as(f"cat {d}vault_root").strip()
        if _same(root, want):
            return d.rstrip("/"), root
    sys.exit(f"no database folder for the open vault {want}")


def snapshot():
    """Stops PLA and copies its databases aside; `restore` puts them back."""
    db_dir = open_vault()[0]
    adb("shell", "am", "force-stop", PKG)
    run_as(f"mkdir -p PLA/m3-backup && cp {db_dir}/pla.db* {db_dir}/cache.db* PLA/m3-backup/")
    return db_dir


def restore(db_dir):
    adb("shell", "am", "force-stop", PKG)
    run_as(f"rm -f {db_dir}/pla.db-wal {db_dir}/pla.db-shm {db_dir}/cache.db-wal {db_dir}/cache.db-shm && cp PLA/m3-backup/* {db_dir}/ && rm -rf PLA/m3-backup")


def pct(xs, q):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(round(q * (len(xs) - 1))))]
