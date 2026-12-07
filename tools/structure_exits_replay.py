"""Replay ATR exits against exits placed at market structure, walk-forward.

Same harness and data as tools/strategy_exits_replay.py (gd-research, the
engine's own plan_markup() and decide()), each variant on the first and the
second half of the history apart. Every structural setting below is the
engine default, fixed before the first run; nothing is fitted on this data.

Variants (per strategy):
  today         the strategy as it ships (preset, or the app template's defaults)
  atr_r         ATR stop + R target, under the house breakeven/trailing as live
  atr_r_bracket the same, bracket untouched (no house rules)
  swing_r       stop beyond the last opposing swing, the same R target
  swing_next    swing stop, target short of the next level (min 1R, else skip)
  level_next    stop beyond the nearest protective level, next-level target

Structural defaults: pad 0.1 ATR, band 0.25-6 ATR (refuse outside), swing
lookback 48 bars, level kinds sr/period/session for stops and
sr/period/session/swing for targets, min_r 1.0, buffer 0.1 ATR, no fallback.

Ticks: M5 bars (XAU, BTC) or H1 bars (indices, gold H1 history) become bid
ticks along open, then low/high in the bar's direction (up bar: low first),
then close, each leg walked in even steps (3 per leg on M5, 8 on H1) so a
stop inside a bar fills near its price; ask = bid + the bar's spread. The
order and the straight-line walk are assumptions, not data.

    python tools/structure_exits_replay.py --research PATH/gd-research.exe \
        --data C:/Users/Jordan/gold-desk/data --out SCRATCH_DIR [--only m5|h1]
"""
import argparse, csv, json, os, subprocess, sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import strategy_exits_replay as base_replay  # noqa: E402
from strategy_exits_replay import HOUSE, OFFSET, request  # noqa: E402

INDEX_SPEC = dict(digits=2, point=0.01, tick_size=0.01, tick_value=0.01, volume_min=0.01, volume_step=0.01, volume_max=100.0,
                  contract_size=1.0, stops_level_points=0, freeze_level_points=0, margin_per_lot=1000.0)
SPECS = base_replay.SPECS  # request() reads this table
SPECS["NAS100"] = dict(INDEX_SPEC, symbol="NAS100", reference_price=20000.0)
SPECS["GER40"] = dict(INDEX_SPEC, symbol="GER40", reference_price=20000.0)

SWING = {"mode": "swing"}
LEVEL = {"mode": "level"}
NEXT = {"mode": "next_level"}
GOLD_MODEL = {"lookback": 12, "stop_atr": 1.0, "h4": "with", "max_mom_atr": 0.0, "max_bar_atr": 0.0, "min_stop": 3.5,
              "max_spread_fraction": 0.1, "continuous": False}
BTC_MODEL = {"lookback": 12, "stop_atr": 1.5, "h4": "not_against", "max_mom_atr": 3.0, "max_bar_atr": 0.0, "min_stop": 65.0,
             "max_spread_fraction": 0.1, "continuous": True}


def common(s, symbol, cooldown):
    week = [True] * 7 if symbol == "BTCUSD" else [True, True, True, True, True, False, False]
    s.update(name=s["id"], enabled=True, symbols=[symbol], risk_pct=0.5, max_positions=1, cooldown_bars=cooldown,
             daily_loss_stop=0.0, session={"start_minute": 0, "end_minute": 0, "days": week})
    return s


def presets(symbol, model):
    sid = "h1_breakout" if symbol == "BTCUSD" else "gold_breakout_h1"
    atr = {"mode": "atr", "multiple": model["stop_atr"]}
    base = common(dict(id=sid, timeframe="H1", entry={"kind": "h1_breakout", "model": model}, with_bias_only=False, tp_r=3.0), symbol, 0)
    # The preset owns its bracket (no house rules either way); "today" is it.
    return base, [("today", dict(stop=atr), True), ("swing_r", dict(stop=SWING), True),
                  ("swing_next", dict(stop=SWING, target=NEXT), True), ("level_next", dict(stop=LEVEL, target=NEXT), True)]


def templates(symbol):
    """The app's Breakout, Break of structure and Bounce off a level templates
    on M15, as StrategyBuilder.toStrategy builds them with their defaults."""
    out = []
    breakout = {"kind": "research", "model": {"setup": "donchian_breakout", "lookback": 20, "higher_timeframe_trend": False,
                                              "higher_timeframe_factor": 4}}
    for sid, entry, bias, stop in [
        ("m15_breakout", breakout, False, {"mode": "atr", "multiple": 1.5}),
        ("m15_bos", {"kind": "structure_break", "kinds": ["bos", "choch"]}, True, {"mode": "last_swing", "pad_atr": 0.25}),
        ("m15_level_bounce", {"kind": "level_bounce", "min_touches": 2}, True, {"mode": "last_swing", "pad_atr": 0.25}),
    ]:
        base = common(dict(id=sid, timeframe="M15", entry=entry, with_bias_only=bias, tp_r=2.0), symbol, 3)
        atr = {"mode": "atr", "multiple": 1.5}
        out.append((base, [("today", dict(stop=stop), True), ("atr_r", dict(stop=atr), True), ("atr_r_bracket", dict(stop=atr), False),
                           ("swing_r", dict(stop=SWING), True), ("swing_next", dict(stop=SWING, target=NEXT), True),
                           ("level_next", dict(stop=LEVEL, target=NEXT), True)]))
    return out


def walk(out, symbol, t, seconds, o, h, l, c, spread, steps):
    """One bar as bid ticks: open, then low and high in the bar's direction
    (up bar: low first), then close, each leg walked in `steps` even steps so
    a stop inside the bar fills near its price, not at the bar's extreme."""
    corners = (o, l, h, c) if c >= o else (o, h, l, c)
    prices = [o]
    for a, b in zip(corners, corners[1:]):
        prices += [a + (b - a) * k / steps for k in range(1, steps + 1)]
    span = seconds * 1000 - 1000
    n = len(prices)
    last = None
    for k, p in enumerate(prices):
        ms = t + span * k // (n - 1)
        if ms == last:
            continue
        last = ms
        out.append({"symbol": symbol, "time_ms": ms, "bid": round(p, 2), "ask": round(p + spread, 2)})


def m5_ticks(path, symbol, steps=3):
    out = []
    with open(path) as f:
        for row in csv.DictReader(f):
            o, h, l, c = (float(row[k]) for k in ("open", "high", "low", "close"))
            walk(out, symbol, int(row["timestamp"]) * 1000, 300, o, h, l, c, float(row.get("spread_price") or 0.0), steps)
    return out


def h1_ticks(path, symbol, steps=8):
    """H1 bars (broker time); spread in points of 0.01."""
    out = []
    with open(path) as f:
        for row in csv.DictReader(f):
            o, h, l, c = (float(row[k]) for k in ("open", "high", "low", "close"))
            walk(out, symbol, int(row["time_broker"]) * 1000, 3600, o, h, l, c, int(row.get("spread") or 0) * 0.01, steps)
    return out


def summary(res):
    rs = []
    for t in res["trades"]:
        risk = abs(t["entry"] - t["initial_stop"])
        if risk > 0:
            rs.append((t["exit"] - t["entry"]) * (1 if t["side"] == "buy" else -1) / risk)
    total = sum(rs)
    peak = dd = run = 0.0
    for r in rs:
        run += r; peak = max(peak, run); dd = max(dd, peak - run)
    wins = sum(1 for r in rs if r > 0)
    rej = {k.split(":")[-1]: v for k, v in res.get("rejected", {}).items()}
    return {"n": len(rs), "sum_r": round(total, 1), "avg_r": round(total / len(rs), 3) if rs else 0.0,
            "win": round(wins / len(rs), 2) if rs else 0.0, "max_dd_r": round(dd, 1),
            "refused": {k: v for k, v in rej.items() if k in ("NoStructure", "StopOutsideBand", "NoTarget", "SpreadTooWide", "MaxPositions")}}


def run_set(a, label, symbol, tk, offset, cases, table):
    mid = tk[len(tk) // 2]["time_ms"]
    mid -= mid % 86_400_000
    halves = {"first": ([q for q in tk if q["time_ms"] < mid], 0), "second": (tk, mid)}
    for base, variants in cases:
        for name, change, house in variants:
            st = dict(base, **change)
            row = {"set": label, "symbol": symbol, "strategy": base["id"], "variant": name}
            for half, (sub, trade_from) in halves.items():
                stem = f"{label}_{symbol}_{base['id']}_{name}_{half}"
                req_path = os.path.join(a.out, stem + ".in.json")
                res_path = os.path.join(a.out, stem + ".out.json")
                if not os.path.exists(res_path):
                    req = request(symbol, sub, [st], HOUSE if house else None, trade_from)
                    req["server_offset_seconds"] = offset
                    with open(req_path, "w") as f:
                        json.dump(req, f)
                    subprocess.run([a.research, req_path, res_path], check=True, stdout=subprocess.DEVNULL)
                    os.remove(req_path)
                with open(res_path) as f:
                    row[half] = summary(json.load(f))
                row[half + "_from"] = sub[0]["time_ms"] if trade_from == 0 else trade_from
                row[half + "_to"] = sub[-1]["time_ms"]
            print(json.dumps(row), flush=True)
            table.append(row)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--research", required=True)
    ap.add_argument("--data", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    table = []
    if a.only in ("", "m5"):
        for symbol in ("XAUUSD", "BTCUSD"):
            tk = m5_ticks(os.path.join(a.data, symbol.lower() + "_m5.csv"), symbol)
            cases = [presets(symbol, BTC_MODEL if symbol == "BTCUSD" else GOLD_MODEL)] + templates(symbol)
            run_set(a, "m5", symbol, tk, OFFSET, cases, table)
    if a.only in ("", "h1"):
        # Broker-time H1 bars: offset 0 keeps broker days and H4 cuts right.
        for symbol, stem in (("XAUUSD", "xauusd"), ("NAS100", "nas100"), ("GER40", "ger40")):
            tk = h1_ticks(os.path.join(a.data, "bars", stem + "_h1_broker_time.csv"), symbol)
            base, variants = presets("XAUUSD", GOLD_MODEL)
            base = dict(base, id="gold_logic_h1", symbols=[symbol])
            run_set(a, "h1", symbol, tk, 0, [(base, variants)], table)
    with open(os.path.join(a.out, "table.json" if not a.only else f"table_{a.only}.json"), "w") as f:
        json.dump(table, f, indent=1)


if __name__ == "__main__":
    sys.exit(main())
