"""Give a brand's hub the MT5 emulator template for every server of its broker.

    python tools/hub_native_template.py state/native-profiles/demo-original.json \
        --hub http://127.0.0.1:8795 --email you@example.com [--tenant talyon] [--broker Vantage]

Reads a native profile exported on the desk and uploads its compatibility
metadata as the "*" template: the hub stamps each phone's own login and
server into it and looks the server's address up by name, so no one handles a
profile file again. The hub password is asked for, or read from
GD_HUB_PASSWORD. Nothing from the profile is printed.
"""

from __future__ import annotations

import argparse
import getpass
import json
import os
import pathlib
import sys
import urllib.error
import urllib.request


def call(url: str, body: dict, token: str | None = None, tenant: str | None = None) -> dict:
    headers = {"Content-Type": "application/json"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    if tenant:
        headers["X-Tenant"] = tenant
    req = urllib.request.Request(url, data=json.dumps(body).encode(), headers=headers, method="POST")
    try:
        with urllib.request.urlopen(req, timeout=20) as r:
            return json.loads(r.read() or b"{}")
    except urllib.error.HTTPError as e:
        raise SystemExit(f"{url}: {e.code} {e.read().decode(errors='replace')[:200]}") from None


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("profile")
    ap.add_argument("--hub", required=True)
    ap.add_argument("--email", required=True)
    ap.add_argument("--tenant", default="talyon")
    ap.add_argument("--broker", default="Vantage")
    args = ap.parse_args()

    raw = json.loads(pathlib.Path(args.profile).read_text(encoding="utf-8-sig"))
    profile = raw.get("profile", raw)
    template = {
        "server": "*",
        "broker": args.broker,
        # Ignored for "*": each server's address is looked up by name. The
        # upload check still wants a well-formed one.
        "address": "unused.invalid:1",
        "client_build": profile["client_build"],
        "server_build": profile["server_build"],
        "environment": profile["environment"],
    }
    password = os.environ.get("GD_HUB_PASSWORD") or getpass.getpass("hub password: ")
    hub = args.hub.rstrip("/")
    tokens = call(f"{hub}/v1/auth/login", {"tenant": args.tenant, "email": args.email, "password": password, "device": "template upload"})
    done = call(f"{hub}/v1/admin/native-profiles", template, token=tokens["access_token"], tenant=args.tenant)
    print(f"uploaded the {done.get('broker') or args.broker} template for every server ({done.get('server')}) to {args.tenant}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
