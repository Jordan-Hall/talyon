"""Nightly copies of the server's databases, each proven to open.

Run by root's crontab on the OVH server (deploy/backup/install.sh). Every
database is copied through SQLite's backup API (the files are in WAL mode, so
a plain file copy of a live one can be torn), the copy is opened and checked
with PRAGMA integrity_check -- the restore test -- and compressed. Fourteen
days are kept in /opt/backups; the PC pulls the newest each day
(tools/pull_backups.ps1), so losing this box loses at most a day.
"""
import datetime
import gzip
import json
import pathlib
import shutil
import sqlite3
import sys

SOURCES = {
    "hub.db": "/opt/gd-hub/data/hub.db",
    "desk-ledger.db": "/opt/gold-desk/desk/data/ledger.db",
    "desk-supervision.db": "/opt/gold-desk/desk/data/supervision.db",
}
ROOT = pathlib.Path("/opt/backups")
KEEP_DAYS = 14


def main() -> int:
    day = datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d")
    out = ROOT / day
    out.mkdir(parents=True, exist_ok=True)
    report = {"day": day, "files": {}}
    ok = True
    for name, src in SOURCES.items():
        copy = out / name
        try:
            with sqlite3.connect(f"file:{src}?mode=ro", uri=True) as a, sqlite3.connect(copy) as b:
                a.backup(b)
            with sqlite3.connect(f"file:{copy}?mode=ro", uri=True) as check:
                verdict = check.execute("PRAGMA integrity_check").fetchone()[0]
            with open(copy, "rb") as f, gzip.open(str(copy) + ".gz", "wb") as g:
                shutil.copyfileobj(f, g)
            copy.unlink()
            report["files"][name] = {"integrity": verdict, "bytes": (out / (name + ".gz")).stat().st_size}
            ok = ok and verdict == "ok"
        except Exception as exc:  # noqa: BLE001 - one bad file must not stop the rest
            report["files"][name] = {"error": str(exc)}
            ok = False
    report["ok"] = ok
    (out / "report.json").write_text(json.dumps(report, indent=1))
    (ROOT / "latest").unlink(missing_ok=True)
    (ROOT / "latest").symlink_to(out.name)
    cutoff = datetime.date.fromisoformat(day) - datetime.timedelta(days=KEEP_DAYS)
    for old in ROOT.iterdir():
        try:
            if old.is_dir() and not old.is_symlink() and datetime.date.fromisoformat(old.name) < cutoff:
                shutil.rmtree(old)
        except ValueError:
            pass
    print(json.dumps(report))
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
