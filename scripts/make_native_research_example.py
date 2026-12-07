"""Generate a small synthetic multi-market research input. No account access.

Prices and contract values are invented fixtures, not Vantage specifications.
Usage: python scripts/make_native_research_example.py OUTPUT.json [--compare]
"""
import argparse
import copy
import json
from pathlib import Path


def example(compare=False):
    contracts = []
    symbols = ["XAUUSD", "BTCUSD", "EURUSD", "XAGUSD"]
    bases = [2000.0, 60000.0, 1.1, 30.0]
    steps = [0.2, 6.0, 0.00002, 0.003]
    for symbol, base, step in zip(symbols, bases, steps):
        tick = step / 20
        contracts.append({"spec": {
            "symbol": symbol, "digits": 6, "point": tick, "tick_size": tick,
            "tick_value": 0.01, "volume_min": 0.01, "volume_step": 0.01,
            "volume_max": 1.0, "contract_size": 1.0, "stops_level_points": 0,
            "freeze_level_points": 0, "margin_per_lot": 100.0, "reference_price": base,
        }, "tick_value_profit": 0.01, "commission_per_lot_per_side": 0.05,
            "slippage_ticks": 1.0, "carry_long_per_day": -1.0,
            "carry_short_per_day": -1.0, "rollover_hour_utc": 0, "triple_weekday": -1})
    strategy = {"id": "research-example", "name": "Synthetic breakout fixture", "enabled": True,
                "symbols": symbols, "timeframe": "M1", "entry": {"kind": "research", "model": {"setup": "donchian_breakout"}},
                "with_bias_only": False, "risk_pct": 0.5, "stop": {"mode": "atr", "multiple": 2.0},
                "tp_r": 2.0, "max_positions": 2, "cooldown_bars": 1,
                "session": {"start_minute": 0, "end_minute": 0, "days": [True] * 7}}
    ticks = []
    for minute in range(180):
        for offset in (0, 1000, 59000):
            for symbol, base, step in zip(symbols, bases, steps):
                bid = base + minute * step + offset / 59000 * step / 10
                ticks.append({"symbol": symbol, "time_ms": minute * 60000 + offset, "bid": bid, "ask": bid + step / 10})
    portfolio = {"currency": "USD", "initial_balance": 250.0, "risk_cap_pct": 3.0,
                 "stop_out_pct": 50.0, "max_quote_age_ms": 120000, "execution_delay_ms": 0,
                 "server_offset_seconds": 0, "contracts": contracts, "strategies": [strategy], "ticks": ticks}
    if not compare:
        return portfolio
    pullback = copy.deepcopy(strategy)
    pullback["id"] = "pullback-example"
    pullback["entry"]["model"]["setup"] = "trend_pullback"
    return {"portfolio": portfolio, "candidates": [{"id": "breakout", "strategies": [strategy]},
            {"id": "pullback", "strategies": [pullback]}],
            "folds": [{"train_start_ms": 0, "train_end_ms": 90 * 60000, "test_end_ms": 120 * 60000}],
            "holdout_start_ms": 140 * 60000, "minimum_closed_trades": 1, "stress_multiplier": 2.0}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path)
    parser.add_argument("--compare", action="store_true")
    args = parser.parse_args()
    with args.output.open("x", encoding="utf-8") as stream:
        json.dump(example(args.compare), stream, indent=2, allow_nan=False)
    print(f"Synthetic example written to {args.output}; not broker data or a performance claim.")
