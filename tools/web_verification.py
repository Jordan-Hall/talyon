"""Serve the built website against a local simulated engine and read-only hub fixtures.

This is a UI smoke environment, not a replacement for gd-hub authentication tests.
It binds only to loopback, reads no credentials and never connects to a broker.
"""
import argparse
import json
from pathlib import Path
import re
import socket
import subprocess
import tempfile
import time
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from urllib.error import HTTPError
from urllib.parse import urlsplit
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=9877)
    parser.add_argument("--sharing-fixture", action="store_true", help="Seed read-only chart sharing metadata with a stale catalogue review")
    parser.add_argument("--engine", type=Path, default=Path.home() / ".cargo-target/debug/examples/mobile_verification.exe")
    args = parser.parse_args()
    assert (ROOT / "web/dist/index.html").is_file(), "Build web/dist first"
    assert args.engine.is_file(), "Build examples/mobile_verification first"
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        engine_port = listener.getsockname()[1]
    audit = ROOT / ".audit"
    audit.mkdir(exist_ok=True)
    directory = Path(tempfile.mkdtemp(prefix="web-verification-", dir=audit))
    output = (directory / "engine.log").open("w", encoding="utf8")
    proc = subprocess.Popen([str(args.engine), str(directory / "engine"), f"127.0.0.1:{engine_port}"], stdout=output, stderr=subprocess.STDOUT,
                            creationflags=subprocess.CREATE_NO_WINDOW if hasattr(subprocess, "CREATE_NO_WINDOW") else 0)
    engine = f"http://127.0.0.1:{engine_port}"
    try:
        for _ in range(60):
            try:
                with urlopen(Request(engine + "/state", headers={"Authorization": "Bearer local-verification-only"}), timeout=2) as reply:
                    state = json.load(reply)
                if state["login"] > 0:
                    break
            except (OSError, HTTPError):
                pass
            if proc.poll() is not None:
                raise RuntimeError("Simulated engine stopped; inspect engine.log")
            time.sleep(0.5)
        else:
            raise RuntimeError("Simulated engine did not start")
        assert state["server"] == "Sim" and state.get("account_mode") == "sim", "Only a simulated demo is permitted"
        user = {"id": 1, "tenant_id": "tmt", "email": "verification@example.invalid", "name": "Verification user", "role": "owner", "role_name": "Owner", "status": "active", "provider": True, "whatsapp": "", "telegram": "", "vantage_user_id": None}
        switches = {k: True for k in ("journal", "live_calls", "hubs_and_events", "trader_profiles", "providers_can_share", "members_can_share", "live_streaming", "copy_markup", "public_scripts")}
        brand = {"id": "tmt", "name": "Local verification", "accent": "#d9a441", "logo_url": None, "registration": "closed", "status": "active", "platform": True, "switches": switches}
        account = {"id": 1, "user_id": 1, "login": state["login"], "server": "Sim", "mode": "demo", "broker": "Sim", "created_ms": 0}
        cap_names = re.findall(r'= "([a-z_.]+)", (?:Tenant|Platform),', (ROOT / "crates/talyon-hub/src/caps.rs").read_text())
        tokens = {"access_token": "local-verification-only", "access_expires_in": 900, "refresh_token": "local-fixture-refresh", "refresh_expires_in": 86400, "user": user}
        connected = False

        class Handler(SimpleHTTPRequestHandler):
            def __init__(self, *params, **kwargs):
                super().__init__(*params, directory=str(ROOT / "web/dist"), **kwargs)

            def log_message(self, *_):
                pass

            def answer(self, value, status=200):
                data = json.dumps(value).encode()
                self.send_response(status)
                self.send_header("Content-Type", "application/json")
                self.send_header("Cache-Control", "no-store")
                self.send_header("Content-Length", str(len(data)))
                self.end_headers()
                self.wfile.write(data)

            def api(self):
                nonlocal connected
                path = urlsplit(self.path).path
                body = self.rfile.read(int(self.headers.get("Content-Length", "0"))) if self.command != "GET" else None
                if path.startswith("/v1/trading/core/"):
                    if not connected:
                        self.answer({"error": "Connect the simulated account first"}, 409)
                        return
                    self.proxy(engine + self.path.removeprefix("/v1/trading/core"), body)
                    return
                if path == "/v1/trading/connect":
                    request = json.loads(body or b"{}")
                    if request.get("account_id") != 1:
                        self.answer({"error": "Unknown simulated account"}, 404)
                        return
                    connected = True
                if path == "/v1/trading/disconnect":
                    connected = False
                    urlopen(Request(engine + "/disarm", data=b"{}", headers={"Authorization": "Bearer local-verification-only", "Content-Type": "application/json"}), timeout=5).close()
                if path == "/v1/auth/logout":
                    connected = False
                    urlopen(Request(engine + "/disarm", data=b"{}", headers={"Authorization": "Bearer local-verification-only", "Content-Type": "application/json"}), timeout=5).close()
                if path.startswith("/v1/trading/"):
                    self.answer({"connected": connected, "account_id": 1 if connected else None, "transport": "native" if connected else None})
                    return
                if path.startswith("/v1/auth/"):
                    self.answer({"ok": True} if path.endswith("logout") else tokens)
                    return
                if path == "/v1/market/bars":
                    self.proxy(engine + "/bars?" + urlsplit(self.path).query, None)
                    return
                fixtures = {
                    "/v1/site": brand, "/v1/me": {"user": user, "tenant": brand, "accounts": [account], "entitled_channels": []},
                    "/v1/me/capabilities": {"member_id": "1", "owner": True, "capabilities": cap_names, "tenant": brand, "acts_on_other_brands": True},
                    "/v1/capabilities": {"capabilities": [{"name": c, "scope": "tenant", "description": c} for c in cap_names]},
                    "/v1/accounts": {"accounts": [account]}, "/v1/channels": {"channels": []}, "/v1/signals": {"events": [], "latest_id": 0},
                    "/v1/me/security": {"totp": False, "email_codes": False, "email_ready": False, "recovery_left": 0},
                    "/v1/admin/members": {"members": []}, "/v1/admin/users": {"users": [user]}, "/v1/admin/accounts": {"accounts": [account]},
                    "/v1/admin/channels": {"channels": []}, "/v1/admin/audit": {"audit": []}, "/v1/admin/roles": {"roles": []},
                    "/v1/admin/telegram": {"username": None, "groups": [], "version": "0"}, "/v1/admin/native-profiles": {"profiles": []},
                    "/v1/admin/live-calls": {"sessions": []}, "/v1/admin/hubs": {"hubs": []}, "/v1/admin/events": {"events": []}, "/v1/admin/traders": {"traders": []},
                    "/v1/platform/tenants": {"tenants": [{"tenant": brand, "channels": []}]}, "/v1/platform/channels": {"channels": []}, "/v1/platform/audit": {"audit": []},
                    "/v1/charts": {"charts": []}, "/v1/providers": {"providers": []}, "/v1/scripts": {"scripts": []}, "/v1/follows": {"following": [], "followers": 0},
                    "/v1/live-calls": {"sessions": []}, "/v1/events": {"events": []}, "/v1/hubs": {"hubs": []}, "/v1/traders": {"traders": []},
                }
                if args.sharing_fixture:
                    chart = {"id": 7, "owner": {"id": 1, "name": "Verification user"}, "symbol": "XAUUSD", "timeframe": "M15", "visibility": "private", "live": False, "version": 1, "copying": False}
                    fixtures["/v1/charts"] = {"charts": [chart]}
                    current = {**chart, "visibility": "brand", "live": True, "version": 3}
                    fixtures["/v1/charts/7"] = {"chart": current, "version": 3, "copying": False, "drawings": []}
                if path in fixtures and self.command == "GET":
                    self.answer(fixtures[path])
                else:
                    self.answer({"error": "Hub fixtures are read-only in this smoke environment"}, 405 if self.command != "GET" else 404)

            def proxy(self, target, body):
                req = Request(target, data=body, method=self.command, headers={"Authorization": "Bearer local-verification-only", "Content-Type": "application/json"})
                try:
                    reply = urlopen(req, timeout=60)
                except HTTPError as error:
                    reply = error
                with reply:
                    self.send_response(reply.status if hasattr(reply, "status") else reply.code)
                    content_type = reply.headers.get("Content-Type", "application/json")
                    self.send_header("Content-Type", content_type)
                    self.send_header("Cache-Control", "no-store")
                    self.end_headers()
                    if content_type.startswith("text/event-stream"):
                        try:
                            while chunk := reply.read1(16384):
                                self.wfile.write(chunk)
                                self.wfile.flush()
                        except OSError:
                            pass
                    else:
                        self.wfile.write(reply.read())

            def do_GET(self):
                path = urlsplit(self.path).path
                wasm_files = {
                    "/__wasm_verify": ("web_wasm_smoke.html", "text/html; charset=utf-8"),
                    "/__wasm_verify.js": ("web_wasm_smoke.js", "text/javascript; charset=utf-8"),
                }
                if path in wasm_files:
                    filename, content_type = wasm_files[path]
                    data = (ROOT / "tools" / filename).read_bytes()
                    self.send_response(200)
                    self.send_header("Content-Type", content_type)
                    self.send_header("Content-Length", str(len(data)))
                    self.send_header("Cache-Control", "no-store")
                    self.send_header("Content-Security-Policy", "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; img-src 'self' data:; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'")
                    self.end_headers()
                    self.wfile.write(data)
                    return
                if self.path.startswith("/v1/"):
                    self.api()
                else:
                    if not (ROOT / "web/dist" / path.lstrip("/")).is_file():
                        self.path = "/index.html"
                    super().do_GET()

            do_POST = do_PUT = do_PATCH = do_DELETE = api

        server = ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
        server.daemon_threads = True
        print(f"Local simulated UI: http://127.0.0.1:{args.port} (any fixture sign-in; CRM reads only)", flush=True)
        server.serve_forever()
    finally:
        proc.terminate()
        proc.wait(timeout=10)
        output.close()


if __name__ == "__main__":
    main()
