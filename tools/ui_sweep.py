"""Walk every screen of the app on a device and report anything that breaks.

A compile proves the code is well-formed, not that a screen renders. This
opens each destination in turn, taps the controls that do not move money, and
watches logcat for crashes and for the app's own error reports.

    python -m tools.ui_sweep --package com.golddesk.mobile.tmt

Deliberately does NOT touch: arm/start trading, buy/sell, close, approve, or
anything that asks for a fingerprint. The point is to find screens that throw,
not to place trades.
"""

from __future__ import annotations

import argparse
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

ADB = r"C:\Android\sdk\platform-tools\adb.exe"

# Never tapped: these place, close, or authorise real trading.
FORBIDDEN = re.compile(
    r"arm|start trading|stop trading|buy|sell|close|place|approve|confirm|"
    r"disarm|remove|forget|delete|sign in|use\b",
    re.I,
)


def adb(*args: str, timeout: int = 60) -> str:
    out = subprocess.run([ADB, *args], capture_output=True, text=True, timeout=timeout)
    return out.stdout


def dump() -> ET.Element | None:
    adb("shell", "uiautomator", "dump", "/sdcard/ui.xml")
    raw = adb("shell", "cat", "/sdcard/ui.xml")
    start = raw.find("<?xml")
    if start < 0:
        return None
    try:
        return ET.fromstring(raw[start:])
    except ET.ParseError:
        return None


def nodes(root: ET.Element) -> list[dict]:
    found = []
    for n in root.iter("node"):
        text = (n.get("text") or "").strip()
        desc = (n.get("content-desc") or "").strip()
        label = text or desc
        if not label:
            continue
        bounds = n.get("bounds") or ""
        m = re.match(r"\[(\d+),(\d+)\]\[(\d+),(\d+)\]", bounds)
        if not m:
            continue
        x1, y1, x2, y2 = (int(v) for v in m.groups())
        found.append({"label": label, "x": (x1 + x2) // 2, "y": (y1 + y2) // 2})
    return found


def tap(x: int, y: int) -> None:
    adb("shell", "input", "tap", str(x), str(y))
    time.sleep(1.2)


def crashes(package: str) -> list[str]:
    raw = adb("logcat", "-d", "-v", "brief")
    out = []
    for line in raw.splitlines():
        if "FATAL EXCEPTION" in line or "AndroidRuntime" in line and package in line:
            out.append(line.strip())
        if "E/" in line and package in line:
            out.append(line.strip())
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--package", required=True)
    ap.add_argument("--activity", default=".MainActivity")
    args = ap.parse_args()

    adb("logcat", "-c")
    adb("shell", "am", "force-stop", args.package)
    adb("shell", "am", "start", "-n", f"{args.package}/{args.activity}")
    time.sleep(6)

    visited: set[str] = set()
    problems: list[str] = []
    screens = 0

    for round_no in range(3):
        root = dump()
        if root is None:
            problems.append("could not read the screen (uiautomator dump failed)")
            break
        # Open the drawer if its handle is there.
        for n in nodes(root):
            if n["label"].lower() in {"menu", "open menu"}:
                tap(n["x"], n["y"])
                break
        root = dump()
        if root is None:
            continue
        targets = [n for n in nodes(root) if n["label"] not in visited and not FORBIDDEN.search(n["label"])]
        if not targets:
            break
        for n in targets:
            visited.add(n["label"])
            tap(n["x"], n["y"])
            screens += 1
            found = crashes(args.package)
            if found:
                problems.append(f"after tapping {n['label']!r}: {found[0][:160]}")
                adb("logcat", "-c")
            # Back to a known place for the next one.
            adb("shell", "input", "keyevent", "KEYCODE_BACK")
            time.sleep(0.8)

    print(f"visited {screens} destination(s): {sorted(visited)}")
    if problems:
        print(f"\n{len(problems)} problem(s):")
        for p in problems:
            print("  -", p)
        return 1
    print("\nno crashes or error logs")
    return 0


if __name__ == "__main__":
    sys.exit(main())
