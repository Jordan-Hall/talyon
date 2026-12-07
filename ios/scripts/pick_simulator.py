"""Print the UDID of an available iPhone simulator on the newest iOS runtime.

Reads `xcrun simctl list devices available -j` on stdin. Runner images change
their simulators often, so CI never names one.
"""
import json
import re
import sys


def version(runtime: str) -> tuple:
    return tuple(int(n) for n in re.findall(r"\d+", runtime.rsplit(".", 1)[-1]))


devices = json.load(sys.stdin)["devices"]
phones = [(version(runtime), d["name"], d["udid"])
          for runtime, items in devices.items() if ".iOS-" in runtime
          for d in items if d.get("isAvailable", True) and d["name"].startswith("iPhone")]
if not phones:
    sys.exit("no available iPhone simulator")
phones.sort(key=lambda p: (p[0], p[1]))
print(phones[-1][2])
