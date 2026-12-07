"""Replay strategies with different exit plans on stored broker M5 bars.

Builds gd-research portfolio requests (research::portfolio, the same plan()
and exit functions the engine runs live) and reports each variant on the
first and second half of the history separately. The variants are fixed in
advance (from the 11 Nov loss review), nothing is fitted here, so both halves
are out of sample for the choice; they are reported apart so a result that
only holds in one half shows as such.

Ticks: each M5 bar becomes four bid ticks, open, then the low and high in the
order the bar's direction suggests (up bar: low first), then close; the ask
is the bid plus the bar's recorded spread. That intrabar order is a stated
assumption, not data.

    python tools/strategy_exits_replay.py --research PATH/gd-research.exe \
        --data C:/Users/Jordan/gold-desk/data --out SCRATCH_DIR
"""
import argparse, csv, json, os, subprocess, sys

OFFSET = 3 * 3600  # Vantage server clock (UTC+3 in summer; a fixed offset here)

SPECS = {
    "XAUUSD": dict(symbol="XAUUSD", digits=2, point=0.01, tick_size=0.01, tick_value=1.0, volume_min=0.01, volume_step=0.01,
                   volume_max=100.0, contract_size=100.0, stops_level_points=0, freeze_level_points=0, margin_per_lot=500.0,
                   reference_price=3500.0),
    "BTCUSD": dict(symbol="BTCUSD", digits=2, point=0.01, tick_size=0.01, tick_value=0.01, volume_min=0.01, volume_step=0.01,
                   volume_max=100.0, contract_size=1.0, stops_level_points=0, freeze_level_points=0, margin_per_lot=1000.0,
                   reference_price=100000.0),
}

HOUSE = {"breakeven": {"enabled": True, "trigger": {"unit": "pips", "value": 20.0}, "lock_pips": 0.0},
         "trailing": {"enabled": True, "activate_after": {"unit": "pips", "value": 30.0}, "distance_pips": 20.0, "step_pips": 5.0}}

VARIANTS = [
    ("house", None),
    ("be0.8", {"breakeven_r": 0.8}),
    ("be0.8+level", {"breakeven_r": 0.8, "target_at_level": True}),
    ("be1.0+trail1ATR@1R", {"breakeven_r": 1.0, "trail_after_r": 1.0, "trail_atr": 1.0}),
    # Add with the trade: two adds, each 1R beyond the last fill, only after
    # the 0.8R breakeven, the basket never risking more than the first trade.
    ("be0.8+add1Rx2", {"breakeven_r": 0.8, "pyramid": {"step_r": 1.0, "max_adds": 2, "require_protected": True,
                                                       "lot_rule": {"rule": "same"}}}),
]


def strategies(symbol):
    week = [True] * 7 if symbol == "BTCUSD" else [True, True, True, True, True, False, False]
    out = []
    if symbol == "BTCUSD":
        model = {"lookback": 12, "stop_atr": 1.5, "h4": "not_against", "max_mom_atr": 3.0, "max_bar_atr": 0.0, "min_stop": 65.0,
                 "max_spread_fraction": 0.1, "continuous": True}
        out.append(dict(id="h1_breakout", timeframe="H1", entry={"kind": "h1_breakout", "model": model}, stop={"mode": "atr", "multiple": 1.5}, tp_r=3.0))
    else:
        model = {"lookback": 12, "stop_atr": 1.0, "h4": "with", "max_mom_atr": 0.0, "max_bar_atr": 0.0, "min_stop": 3.5,
                 "max_spread_fraction": 0.1, "continuous": False}
        out.append(dict(id="gold_breakout_h1", timeframe="H1", entry={"kind": "h1_breakout", "model": model}, stop={"mode": "atr", "multiple": 1.0}, tp_r=3.0))
    # The app's Breakout template on M15 with a 1 ATR stop and 1.9R target:
    # the shape of the live gold strategy the loss review is about (its own
    # JSON lives on the phone and is not in the stored data).
    out.append(dict(id="m15_breakout_atr", timeframe="M15",
                    entry={"kind": "research", "model": {"setup": "donchian_breakout", "lookback": 20}},
                    stop={"mode": "atr", "multiple": 1.0}, tp_r=1.9))
    for s in out:
        s.update(name=s["id"], enabled=True, symbols=[symbol], with_bias_only=False, risk_pct=0.5,
                 session={"start_minute": 0, "end_minute": 0, "days": week}, max_positions=1, cooldown_bars=0, daily_loss_stop=0.0)
    return out


def ticks(path, symbol):
    out = []
    with open(path) as f:
        for row in csv.DictReader(f):
            t = int(row["timestamp"]) * 1000
            o, h, l, c = (float(row[k]) for k in ("open", "high", "low", "close"))
            spread = float(row.get("spread_price") or 0.0)
            path_ = (o, l, h, c) if c >= o else (o, h, l, c)
            for dt, p in zip((0, 60_000, 180_000, 290_000), path_):
                out.append({"symbol": symbol, "time_ms": t + dt, "bid": round(p, 2), "ask": round(p + spread, 2)})
    return out


def request(symbol, tk, strats, house, trade_from):
    return {"currency": "USD", "initial_balance": 100000.0, "risk_cap_pct": 100.0, "stop_out_pct": 20.0,
            "max_quote_age_ms": 4 * 24 * 3600 * 1000, "execution_delay_ms": 0, "server_offset_seconds": OFFSET,
            "trade_from_ms": trade_from, "house": house,
            "contracts": [{"spec": SPECS[symbol], "tick_value_profit": SPECS[symbol]["tick_value"], "commission_per_lot_per_side": 0.0,
                           "slippage_ticks": 0.0, "carry_long_per_day": 0.0, "carry_short_per_day": 0.0, "rollover_hour_utc": 21,
                           "triple_weekday": -1}],
            "strategies": strats, "ticks": tk}


def summary(trades):
    rs = []
    for t in trades:
        risk = abs(t["entry"] - t["initial_stop"])
        if risk > 0:
            rs.append((t["exit"] - t["entry"]) * (1 if t["side"] == "buy" else -1) / risk)
    total = sum(rs)
    peak = dd = run = 0.0
    for r in rs:
        run += r; peak = max(peak, run); dd = max(dd, peak - run)
    wins = sum(1 for r in rs if r > 0)
    return {"n": len(rs), "sum_r": round(total, 1), "avg_r": round(total / len(rs), 3) if rs else 0.0,
            "win": round(wins / len(rs), 2) if rs else 0.0, "max_dd_r": round(dd, 1)}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--research", required=True)
    ap.add_argument("--data", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--symbols", default="XAUUSD,BTCUSD")
    a = ap.parse_args()
    os.makedirs(a.out, exist_ok=True)
    table = []
    for symbol in a.symbols.split(","):
        tk = ticks(os.path.join(a.data, symbol.lower() + "_m5.csv"), symbol)
        mid = tk[len(tk) // 2]["time_ms"]
        mid -= mid % 86_400_000
        halves = {"first": ([q for q in tk if q["time_ms"] < mid], 0), "second": (tk, mid)}
        for base in strategies(symbol):
            for name, exits in VARIANTS:
                st = dict(base)
                if exits is not None:
                    st["exits"] = exits
                row = {"symbol": symbol, "strategy": base["id"], "variant": name}
                for half, (sub, trade_from) in halves.items():
                    stem = f"{symbol}_{base['id']}_{name}_{half}".replace("+", "_").replace("@", "_")
                    req_path = os.path.join(a.out, stem + ".in.json")
                    res_path = os.path.join(a.out, stem + ".out.json")
                    if not os.path.exists(res_path):
                        with open(req_path, "w") as f:
                            json.dump(request(symbol, sub, [st], HOUSE if exits is None else None, trade_from), f)
                        subprocess.run([a.research, req_path, res_path], check=True, stdout=subprocess.DEVNULL)
                        os.remove(req_path)
                    with open(res_path) as f:
                        res = json.load(f)
                    row[half] = summary(res["trades"])
                    row[half + "_from"] = sub[0]["time_ms"] if trade_from == 0 else trade_from
                    row[half + "_to"] = sub[-1]["time_ms"]
                print(json.dumps(row), flush=True)
                table.append(row)
    with open(os.path.join(a.out, "table.json"), "w") as f:
        json.dump(table, f, indent=1)


if __name__ == "__main__":
    sys.exit(main())
