"""Exercise one isolated gd-core instance. Demo trading requires an exact identity.

    py tools/engine_e2e.py sim
    py tools/engine_e2e.py webterm --env harness-3.env --expect-login 10000001 \
        --expect-server VantageMarkets-Demo --confirm-demo
    py tools/engine_e2e.py native --env harness-3.env --expect-login 10000001 \
        --expect-server VantageMarkets-Demo --confirm-demo --profile PROFILE --address HOST:PORT

The account must start with an empty book unless --preserve-existing is set.
Existing tickets are never mutation targets. Each run has its own port, data
folder, token and comment tags. A failed/unknown mutation ends the sequence:
no cleanup closes or cancels are guessed or resent. Evidence identifies any
remaining owned exposure. Simulation never reads a broker credential file.
"""
from __future__ import annotations

import argparse
import contextlib
import json
import math
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request


class CheckFailed(RuntimeError):
    pass


def require(condition, message):
    if not condition:
        raise CheckFailed(message)


def short_id(value):
    """The engine's FNV reconciliation tag, over the complete mutation ID."""
    value_hash = 0xCBF29CE484222325
    for byte in value.encode():
        value_hash = ((value_hash ^ byte) * 0x100000001B3) & ((1 << 64) - 1)
    return f"{((value_hash >> 32) ^ value_hash) & 0xFFFFFFFF:08x}"


def owns(row, tag, symbol):
    comment = row.get("comment", "")
    return row.get("symbol") == symbol and (comment == tag or comment.endswith("#" + tag))


def read_env(path):
    values = {}
    for line in Path(path).read_text(encoding="utf-8-sig").splitlines():
        line = line.strip()
        if line and not line.startswith("#") and "=" in line:
            key, value = line.split("=", 1)
            value = value.strip()
            if len(value) >= 2 and value[0] == value[-1] and value[0] in "\"'":
                value = value[1:-1]
            values[key.strip()] = value
    return values


def clean_environment():
    return {key: value for key, value in os.environ.items()
            if not key.upper().startswith(("CORE_", "MT5_", "BRIDGE_", "TELEGRAM_", "TDLIB_", "RISK_EVENTS_"))}


def available_port():
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        return listener.getsockname()[1]


class Run:
    def __init__(self, args):
        self.args = args
        self.id = secrets.token_hex(6)
        self.directory = Path(tempfile.mkdtemp(prefix=f"gde2e-{self.id}-", dir=args.output_dir))
        self.base = f"http://127.0.0.1:{available_port()}"
        self.token = "local-verification-only" if args.mode == "sim" else secrets.token_hex(24)
        self.engine_id = "mobile-verification" if args.mode == "sim" else f"e2e-{self.id}"
        self.login = 1 if args.mode == "sim" else args.expect_login
        self.server = "Sim" if args.mode == "sim" else args.expect_server
        self.channel = -int(self.id, 16)
        self.message = int(time.time() * 1000)
        self.tags = set()
        self.owned_positions = set()
        self.owned_orders = set()
        self.pending_proof = False
        self.proc = None
        self.log = None
        self.started = time.time()
        self.report = {"run_id": self.id, "mode": args.mode, "expected_login": self.login,
                       "expected_server": self.server, "started_at": self.started,
                       "directory": str(self.directory), "steps": [], "requests": [], "mutations": []}

    def request(self, method, path, body=None, timeout=10):
        before = time.monotonic()
        req = urllib.request.Request(self.base + path, method=method,
            headers={"Authorization": "Bearer " + self.token, "Content-Type": "application/json"},
            data=None if body is None else json.dumps(body).encode())
        try:
            with urllib.request.urlopen(req, timeout=timeout) as response:
                code, raw = response.status, response.read()
        except urllib.error.HTTPError as error:
            code, raw = error.code, error.read()
        finally:
            self.report["requests"].append({"method": method, "path": path,
                                           "seconds": round(time.monotonic() - before, 4)})
        result = json.loads(raw or b"null")
        require(code == 200, f"{method} {path}: HTTP {code}: {result}")
        return result

    def identity(self, state):
        require(state.get("login") == self.login and state.get("server") == self.server,
                "broker identity differs from the explicit expected login/server")
        mode = "sim" if self.args.mode == "sim" else "demo"
        require(state.get("account_mode") == mode, f"expected {mode} account; actual mode {state.get('account_mode')!r}")
        engine = state.get("engine", {})
        require(engine.get("engine_id") == self.engine_id, "response came from another engine instance")
        transport = {"sim": "sim", "native": "mt5-native", "webterm": "webterm"}[self.args.mode]
        require(engine.get("transport") == transport, f"wrong transport: {engine.get('transport')!r}")
        require(engine.get("transport_up"), "broker transport is not up")
        return state

    def state(self):
        require(self.proc is None or self.proc.poll() is None, "owned engine exited; inspect engine.log")
        return self.identity(self.request("GET", "/state"))

    def wait(self, label, predicate, seconds=None, mutation=False):
        deadline = time.monotonic() + (seconds or self.args.wait)
        last = None
        while time.monotonic() < deadline:
            last = self.state()
            if predicate(last):
                if mutation:
                    require(not last.get("engine", {}).get("uncertain"), "engine still reports an unconfirmed command")
                    self.pending_proof = False
                return last
            time.sleep(0.25)
        raise CheckFailed(f"{label} not observed within {seconds or self.args.wait}s")

    def step(self, label, action):
        before = time.monotonic()
        row = {"name": label, "ok": False}
        self.report["steps"].append(row)
        try:
            result = action()
            row["ok"] = True
            return result
        except Exception as error:
            row["error"] = str(error)
            raise
        finally:
            row["seconds"] = round(time.monotonic() - before, 3)
            self.save()
            print(f"{'PASS' if row['ok'] else 'FAIL'} {label}: {row['seconds']:.2f}s", flush=True)

    def save(self):
        path = self.directory / "evidence.json"
        path.write_text(json.dumps(self.report, indent=2, allow_nan=False), encoding="utf-8")

    def launch(self):
        env = clean_environment()
        bind = self.base.removeprefix("http://")
        executable = self.args.exe or Path.home() / ".cargo-target" / "debug" / (
            "examples/mobile_verification.exe" if self.args.mode == "sim" else "gd-cored.exe")
        require(Path(executable).is_file(), f"build executable first: {executable}")
        if self.args.mode == "sim":
            command = [str(executable), str(self.directory / "engine"), bind]
        else:
            require(self.args.confirm_demo, "demo trading requires --confirm-demo")
            require(self.args.env and self.login and self.server, "supply --env, --expect-login and --expect-server")
            account = read_env(self.args.env)
            configured_login = int(account.get("MT5_LOGIN") or account.get("MT5_ACCOUNT") or 0)
            require(configured_login == self.login and account.get("MT5_SERVER") == self.server,
                    "credential file does not match the explicit expected login/server")
            require(bool(account.get("MT5_PASSWORD")), "credential file has no MT5_PASSWORD")
            env.update(CORE_BIND=bind, CORE_TOKEN=self.token, CORE_DATA_DIR=str(self.directory / "engine"),
                CORE_ENGINE_ID=self.engine_id, CORE_TRANSPORT=self.args.mode, CORE_SYMBOLS=self.args.symbol,
                CORE_FIND_ONLY="0", MT5_ACCOUNT=str(self.login), MT5_PASSWORD=account["MT5_PASSWORD"],
                MT5_SERVER=self.server, RUST_LOG="gd_core=info")
            if self.args.mode == "native":
                require(self.args.profile and self.args.address, "native mode requires --profile and --address")
                profile = json.loads(Path(self.args.profile).read_text(encoding="utf-8-sig"))
                expected = profile.get("account", {})
                require(expected.get("login") == self.login and expected.get("server") == self.server
                        and expected.get("mode") == "demo" and not expected.get("read_only"),
                        "native profile is not this exact writable demo account")
                env.update(MT5_LOGIN_PROFILE=str(Path(self.args.profile).resolve()), MT5_ADDRESS=self.args.address)
            command = [str(executable)]
        self.log = (self.directory / "engine.log").open("w", encoding="utf-8")
        flags = subprocess.CREATE_NO_WINDOW if os.name == "nt" else 0
        self.proc = subprocess.Popen(command, env=env, stdout=self.log, stderr=subprocess.STDOUT, creationflags=flags)
        self.report["pid"] = self.proc.pid
        deadline = time.monotonic() + 120
        while time.monotonic() < deadline:
            require(self.proc.poll() is None, "engine exited during startup; inspect engine.log")
            try:
                raw = self.request("GET", "/state", timeout=3)
            except (OSError, urllib.error.URLError):
                time.sleep(0.25)
                continue
            if raw.get("login", 0) > 0:
                self.identity(raw)
                break
            time.sleep(0.25)
        else:
            raise CheckFailed("no authenticated account within 120s")
        state = self.wait("fresh executable quote", lambda s: self.args.symbol in s.get("quotes", {})
                          and s["quotes"][self.args.symbol].get("bid", 0) > 0
                          and s.get("specs", {}).get(self.args.symbol, {}).get("tick_value", 0) > 0
                          and s.get("specs", {}).get(self.args.symbol, {}).get("tick_size", 0) > 0)
        require(not state["engine"]["armed"], "fresh engine unexpectedly armed")
        require(self.args.preserve_existing or (not state.get("positions") and not state.get("orders")),
                "test requires an empty broker book; existing trades were not changed")
        require(not state["engine"].get("uncertain"), "fresh engine has uncertain commands")
        self.report["initial_state"] = state
        self.spec = state["specs"][self.args.symbol]
        require(self.spec["volume_min"] <= 0.01 and self.spec["volume_max"] >= 0.02, "symbol cannot trade 0.01 lots")
        require(abs(0.01 / self.spec["volume_step"] - round(0.01 / self.spec["volume_step"])) < 1e-6,
                "symbol volume step does not permit the 0.01 partial close")
        self.initial_balance = state["balance"]

    def price(self, value):
        tick = self.spec.get("tick_size") or self.spec["point"]
        return round(round(value / tick) * tick, self.spec["digits"])

    def quote(self):
        state = self.state()
        quote = state["quotes"][self.args.symbol]
        age = int(time.time() * 1000) - quote["time_ms"]
        require(-2000 <= age < 5000 and quote["ask"] >= quote["bid"] > 0, f"stale/invalid quote (age {age}ms)")
        return quote

    def configure(self):
        settings = self.request("GET", "/settings")
        settings["strategies"] = []
        settings["signal_channels"] = []
        if "daily_target" in settings:
            settings["daily_target"]["enabled"] = False
        for rule in [settings.get("default_rules", {}), *settings.get("rules", {}).values()]:
            for kind in ("breakeven", "trailing", "layering"):
                if kind in rule:
                    rule[kind]["enabled"] = False
        self.request("PUT", "/settings", settings)
        self.request("POST", "/arm", {"warning_read": True, "real_account": False})
        require(self.state()["engine"]["armed"], "engine did not arm")

    def mutate(self, label, command):
        require(not self.pending_proof, "prior mutation is not proven; dependent mutation suppressed")
        state = self.state()
        require(not state["engine"].get("uncertain"), "engine has an uncertain command; dependent mutation suppressed")
        identity = f"e2e-{self.id}-{label}"
        tag = short_id(identity)
        if command["type"] in ("market", "pending"):
            command["comment"] = f"e2e-{self.id}"
            self.tags.add(tag)
        entry = {"id": identity, "tag": tag, "command": command, "at": time.time()}
        self.report["mutations"].append(entry)
        self.pending_proof = True
        self.save()
        entry["result"] = self.request("POST", "/mutate", {"client_mutation_id": identity, "command": command}, timeout=45)
        require(entry["result"].get("ok"), f"mutation {identity} has no success receipt: {entry['result']}")
        return tag

    def owned(self, state, collection, tag):
        matches = [row for row in state.get(collection, []) if owns(row, tag, self.args.symbol)]
        require(len(matches) <= 1, "one run mutation produced more than one broker item")
        return matches[0] if matches else None

    def market(self):
        quote = self.quote()
        self.distance = max(20.0, 5 * self.spec.get("stops_level_points", 0) * self.spec["point"])
        self.sl, self.tp = self.price(quote["bid"] - self.distance), self.price(quote["ask"] + self.distance)
        self.market_tag = self.mutate("market", {"type": "market", "symbol": self.args.symbol, "side": "buy", "volume": 0.02, "sl": self.sl, "tp": self.tp})
        state = self.wait("owned market position", lambda s: self.owned(s, "positions", self.market_tag), mutation=True)
        position = self.owned(state, "positions", self.market_tag)
        require(abs(position["volume"] - 0.02) < 1e-8 and position["side"] == "buy", "unexpected fill side/volume")
        require(abs(position["sl"] - self.sl) < self.spec["point"] and abs(position["tp"] - self.tp) < self.spec["point"], "market fill lost its stop or target")
        self.position = position["ticket"]
        self.owned_positions.add(self.position)

    def profit(self):
        samples = []
        deadline = time.monotonic() + 12
        while time.monotonic() < deadline:
            state = self.state()
            position = self.owned(state, "positions", self.market_tag)
            require(position is not None and position["ticket"] == self.position, "owned position disappeared during live P/L check")
            quote = state["quotes"][self.args.symbol]
            expected = (quote["bid"] - position["price_open"]) / self.spec["tick_size"] * self.spec["tick_value"] * position["volume"]
            tolerance = max(0.10, abs(expected) * 0.03, 2 * self.spec["tick_value"] * position["volume"])
            require(math.isfinite(position["profit"]) and abs(position["profit"] - expected) <= tolerance,
                    f"live P/L {position['profit']} disagrees with tick-value estimate {expected:.4f}")
            require(all(math.isfinite(state[field]) for field in ("balance", "equity", "margin", "margin_free")), "nonfinite account totals")
            samples.append({"bid": quote["bid"], "profit": position["profit"], "equity": state["equity"]})
            if len({row["bid"] for row in samples}) > 1 and len({row["profit"] for row in samples}) > 1:
                self.report["profit_samples"] = samples
                return
            time.sleep(0.25)
        raise CheckFailed("price/P&L did not both change within 12s; closed market or frozen feed")

    def require_owned_position(self, volume=None):
        # The ticket came from this run's tagged position when it opened. A
        # partial close makes the broker blank the comment, so the remainder
        # is known by its ticket from then on.
        position = next((p for p in self.state().get("positions", [])
                         if p["ticket"] == self.position and p["symbol"] == self.args.symbol), None)
        require(position is not None, "mutation target is not this run's position")
        if volume is not None:
            require(abs(position["volume"] - volume) < 1e-8, "owned position volume changed unexpectedly")

    def modify_position(self):
        self.require_owned_position()
        quote = self.quote()
        sl, tp = self.price(quote["bid"] - self.distance * 0.8), self.price(quote["ask"] + self.distance * 0.8)
        self.mutate("modify-position", {"type": "modify_position", "ticket": self.position, "sl": sl, "tp": tp})
        self.wait("modified position", lambda s: any(p["ticket"] == self.position and owns(p, self.market_tag, self.args.symbol)
                  and abs(p["sl"] - sl) < self.spec["point"] and abs(p["tp"] - tp) < self.spec["point"] for p in s.get("positions", [])), mutation=True)

    def close_position(self, partial):
        self.require_owned_position(0.02 if partial else 0.01)
        self.mutate("partial-close" if partial else "close", {"type": "close_position", "ticket": self.position, "volume": 0.01 if partial else None})
        if partial:
            self.wait("0.01-lot remainder", lambda s: any(p["ticket"] == self.position and p["symbol"] == self.args.symbol
                      and abs(p["volume"] - 0.01) < 1e-8 for p in s.get("positions", [])), mutation=True)
        else:
            self.wait("fully closed position", lambda s: all(p["ticket"] != self.position for p in s.get("positions", [])), mutation=True)

    def history(self):
        deadline = time.monotonic() + self.args.wait
        while time.monotonic() < deadline:
            query = f"/deals?from={int(self.started)-5}&to={int(time.time())+1}"
            deals = self.request("GET", query, timeout=130)
            ours = [d for d in deals if d.get("position_id") == self.position and d.get("symbol") == self.args.symbol]
            exits = [d for d in ours if d.get("entry") in ("out", "in_out")]
            entries = [d for d in ours if d.get("entry") in ("in", "in_out")]
            if sum(d["volume"] for d in exits) >= 0.02 - 1e-8 and entries:
                require(sum(d["volume"] for d in exits) <= 0.02 + 1e-8, "more exit volume than this run opened")
                require(any(owns(d, self.market_tag, self.args.symbol) for d in entries), "history entry lacks this run's exact tag")
                require(len(exits) >= 2, "partial and full close did not produce distinct exit deals")
                state = self.state()
                realized = sum(d.get("profit", 0) + d.get("swap", 0) + d.get("commission", 0) for d in ours)
                delta = state["balance"] - self.initial_balance
                require(abs(delta - realized) <= 0.05, f"balance delta {delta:.4f} disagrees with owned deal P/L {realized:.4f}")
                self.report["owned_deals"] = ours
                self.report["balance_check"] = {"initial": self.initial_balance, "final": state["balance"], "realized": realized}
                return
            time.sleep(1)
        raise CheckFailed("owned entry/partial/full close history did not arrive")

    def pending(self):
        quote = self.quote()
        self.pending_price = self.price(quote["bid"] - 1.5 * self.distance)
        self.pending_tag = self.mutate("pending", {"type": "pending", "symbol": self.args.symbol, "kind": "buy_limit", "volume": 0.01,
            "price": self.pending_price, "sl": self.price(self.pending_price-self.distance), "tp": self.price(self.pending_price+self.distance), "stop_limit": 0, "expiry": 0})
        state = self.wait("owned pending order", lambda s: self.owned(s, "orders", self.pending_tag), mutation=True)
        order = self.owned(state, "orders", self.pending_tag)
        require(abs(order["volume"] - 0.01) < 1e-8, "pending volume is not 0.01")
        self.order = order["ticket"]
        self.owned_orders.add(self.order)

    def modify_order(self):
        require(any(o["ticket"] == self.order and owns(o, self.pending_tag, self.args.symbol) for o in self.state().get("orders", [])), "modify target lacks this run's tag")
        price = self.price(self.pending_price - max(1.0, self.spec["point"] * 10))
        self.mutate("modify-order", {"type": "modify_order", "ticket": self.order, "price": price,
                                    "sl": self.price(price-self.distance), "tp": self.price(price+self.distance)})
        self.wait("modified pending order", lambda s: any(o["ticket"] == self.order and owns(o, self.pending_tag, self.args.symbol)
                  and abs(o["price"] - price) < self.spec["point"] for o in s.get("orders", [])), mutation=True)

    def cancel_order(self, ticket, tag, label):
        require(any(o["ticket"] == ticket and owns(o, tag, self.args.symbol) for o in self.state().get("orders", [])),
                "cancel target no longer has this run's exact ownership tag")
        self.mutate(label, {"type": "cancel_order", "ticket": ticket})
        self.wait("cancelled owned order", lambda s: all(o["ticket"] != ticket for o in s.get("orders", [])), mutation=True)

    def signal(self):
        quote = self.quote()
        entry = self.price(quote["bid"] - self.distance)
        settings = self.request("GET", "/settings")
        settings["signal_channels"] = [{"id": self.channel, "name": f"e2e-{self.id}", "mode": "auto", "default_symbol": self.args.symbol,
            "symbols": [self.args.symbol], "lots_per_100": 0.0, "risk_pct": 0.000001, "risk_cap_pct": 0.000001,
            "max_layers": 1, "range_layers": 1, "ladder_layers": 1, "max_baskets": 1,
            "max_stop_pips": 10000, "max_entry_distance_pct": 10}]
        self.request("PUT", "/settings", settings)
        identity = f"bkt-{abs(self.channel)}-{self.message}-leg0"
        tag = short_id(identity)
        self.tags.add(tag)
        self.pending_proof = True
        response = self.request("POST", "/signals/inbound", {"channel_id": self.channel, "channel": f"e2e-{self.id}", "message_id": self.message,
            # The target sits above the live price: one already reached makes
            # the engine cancel the order at once as "the move happened".
            "text": f"BUY {self.args.symbol} {entry}\nSL {self.price(entry-self.distance)}\nTP {self.price(quote['ask']+self.distance)}"}, timeout=45)
        self.report["signal_response"] = response
        state = self.wait("exact signal-owned pending order", lambda s: self.owned(s, "orders", tag), mutation=True)
        order = self.owned(state, "orders", tag)
        require(abs(order["volume"] - 0.01) < 1e-8, "signal did not stay at 0.01 lots")
        baskets = self.request("GET", "/signals")["baskets"]
        require(any(b.get("channel_id") == self.channel and b.get("message_id") == self.message and order["ticket"] in b.get("tickets", []) for b in baskets),
                "signal basket does not own the exact tagged broker ticket")
        self.owned_orders.add(order["ticket"])
        self.cancel_order(order["ticket"], tag, "cancel-signal")

    def finish(self):
        # No broker cleanup is attempted here. In particular, an unknown close
        # is never repeated under a fresh ID, even if its position is visible.
        if self.pending_proof and self.proc is not None and self.proc.poll() is None:
            with contextlib.suppress(Exception):
                self.request("POST", "/disarm", {})
                deadline = time.monotonic() + self.args.wait
                while time.monotonic() < deadline:
                    observed = self.state()
                    if not observed.get("engine", {}).get("uncertain"):
                        break
                    time.sleep(1)
        with contextlib.suppress(Exception):
            state = self.state()
            self.report["final_state"] = state
            self.report["remaining_owned"] = {kind: [r for r in state.get(kind, []) if any(owns(r, tag, self.args.symbol) for tag in self.tags)]
                                               for kind in ("positions", "orders")}
        if self.proc is not None and self.proc.poll() is None:
            with contextlib.suppress(Exception):
                self.request("POST", "/disarm", {})
            self.proc.terminate()
            try:
                self.proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait(timeout=5)
        if self.log:
            self.log.close()
        self.report["unresolved_mutation"] = self.pending_proof
        self.report["finished_at"] = time.time()
        self.save()

    def verify_no_owned_exposure(self):
        state = self.state()
        require(not state["engine"].get("uncertain"), "engine still has an unconfirmed command")
        for collection in ("positions", "orders"):
            require(not any(any(owns(row, tag, self.args.symbol) for tag in self.tags) for row in state.get(collection, [])),
                    "an order or position owned by this run remains open")
        original = self.report["initial_state"]
        existing = {row["ticket"] for collection in ("positions", "orders") for row in original.get(collection, [])}
        targets = {entry["command"]["ticket"] for entry in self.report["mutations"] if "ticket" in entry["command"]}
        require(existing.isdisjoint(targets), "test attempted to mutate a pre-existing ticket")


def parser():
    result = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    result.add_argument("mode", choices=("sim", "native", "webterm"))
    result.add_argument("--env", type=Path)
    result.add_argument("--expect-login", type=int)
    result.add_argument("--expect-server")
    result.add_argument("--confirm-demo", action="store_true")
    result.add_argument("--profile", type=Path)
    result.add_argument("--address")
    result.add_argument("--exe", type=Path)
    result.add_argument("--symbol", default="XAUUSD")
    result.add_argument("--output-dir", type=Path)
    result.add_argument("--wait", type=float, default=120)
    result.add_argument("--skip-signal", action="store_true")
    result.add_argument("--preserve-existing", action="store_true", help="leave existing broker orders/positions untouched; test only this run's exact tags")
    return result


def main(argv=None):
    args = parser().parse_args(argv)
    run = Run(args)
    failed = False
    try:
        run.step("verify exact account, initial book and price", run.launch)
        run.step("configure isolated engine and arm", run.configure)
        run.step("market buy 0.02 with SL/TP", run.market)
        run.step("active P/L follows live price", run.profit)
        run.step("modify market SL/TP", run.modify_position)
        run.step("partial close 0.01", lambda: run.close_position(True))
        run.step("close remaining 0.01", lambda: run.close_position(False))
        run.step("owned deal history and realized balance", run.history)
        run.step("place pending 0.01", run.pending)
        run.step("modify pending price/SL/TP", run.modify_order)
        run.step("cancel owned pending", lambda: run.cancel_order(run.order, run.pending_tag, "cancel"))
        if not args.skip_signal:
            run.step("signal creates and cancels its owned 0.01 order", run.signal)
        run.step("no owned exposure or uncertain commands remain", run.verify_no_owned_exposure)
    except (Exception, KeyboardInterrupt) as error:
        failed = True
        run.report["failure"] = str(error)
        print(f"Stopped: {error}. No further trading or guessed cleanup.", flush=True)
    finally:
        run.finish()
        print(f"Evidence: {run.directory / 'evidence.json'}", flush=True)
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
