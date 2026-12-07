"""Run a gd-core native example against one of the saved native accounts.

    python tools/run_native_example.py <example> <account> [KEY=VALUE ...]

<account> is a name from state/native-accounts.json (demo-second, ...). Its
login, password and server come from the env file it names and go only into
the example's environment; the output has the password and login masked.
"""

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def main() -> int:
    example, name, *extra = sys.argv[1:]
    accounts = json.loads((ROOT / "state" / "native-accounts.json").read_text(encoding="utf-8"))
    accounts = accounts if isinstance(accounts, list) else accounts["accounts"]
    account = next(a for a in accounts if a["name"] == name)
    env = dict(os.environ)
    for line in Path(account["config_path"]).read_text(encoding="utf-8").splitlines():
        m = re.match(r"\s*(MT5_ACCOUNT|MT5_LOGIN|MT5_PASSWORD|MT5_SERVER)\s*=(.*)", line)
        if m:
            env[m.group(1)] = m.group(2).strip().strip('"')
    if "MT5_ACCOUNT" in env:
        env["MT5_LOGIN"] = env.pop("MT5_ACCOUNT")
    env["MT5_ADDRESS"] = account["address"]
    env["MT5_LOGIN_PROFILE"] = account["profile_path"]
    for kv in extra:
        k, v = kv.split("=", 1)
        env[k] = env["MT5_LOGIN"] if v == "@login" else v
    exe = Path.home() / ".cargo-target" / "release" / "examples" / f"{example}.exe"
    if sys.platform == "win32":
        # Keep the PC awake for the run: a soak lasts hours, idle sleep comes after 15 minutes.
        import ctypes
        ctypes.windll.kernel32.SetThreadExecutionState(0x80000000 | 0x00000001)
    # Line by line, so a run that hangs or is killed still leaves its log.
    p = subprocess.Popen([str(exe)], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, bufsize=1)
    assert p.stdout is not None
    for line in p.stdout:
        print(line.replace(env["MT5_PASSWORD"], "***").replace(env["MT5_LOGIN"], "<login>"), end="", flush=True)
    return p.wait()


if __name__ == "__main__":
    raise SystemExit(main())
