"""Write the trade-review fixture: BTCUSD M15 candles around one buy.

The story, so every replay state has something to show: a fall, equal highs
left above (liquidity), a range with a resistance, a sweep of the equal lows,
a CHoCH up, the buy, the resistance broken into support, a partial close with
the stop to breakeven, a BOS up, the equal highs taken, the target hit.

    python tools/make_review_fixture.py

writes fixtures/trade-review-btc.json with the request
only ("bars", "trade", "review"). The gd-core test fills in "expected" (the
engine's answer) with GD_UPDATE_FIXTURES=1, and every host test reads it.
"""
import json
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "fixtures/trade-review-btc.json"
START = 1_791_072_000  # 2026-10-04 00:00 UTC
TF = 900

# (index, close) waypoints; closes between them are linear plus a small wave.
WAYPOINTS = [
    (0, 85_480), (12, 85_380), (20, 85_430), (30, 85_250), (38, 85_330), (44, 85_150),
    (50, 85_285), (55, 85_200), (62, 85_282), (70, 85_050), (78, 84_980), (84, 84_840),
    (90, 84_700), (95, 84_640), (100, 84_820), (105, 85_015), (110, 84_860), (118, 84_640),
    (122, 84_760), (126, 84_850), (131, 84_720), (136, 84_690), (139, 84_660), (140, 84_650),
    (143, 84_800), (146, 84_950), (147, 84_990), (149, 84_950), (150, 84_980),
    (153, 85_090), (156, 85_150), (158, 85_175), (160, 85_120), (162, 85_085), (164, 85_160),
    (167, 85_230), (170, 85_290), (171, 85_320), (173, 85_360), (174, 85_390),
    (180, 85_330), (190, 85_380), (204, 85_310),
]
WAVE = [0, 14, -6, 10, -12, 4, -8, 12]
# Wicks above and below the body.
UP_WICK = [9, 16, 6, 22, 11, 7, 18, 13]
DOWN_WICK = [12, 7, 19, 8, 15, 21, 6, 10]


def closes():
    out = []
    for (a, pa), (b, pb) in zip(WAYPOINTS, WAYPOINTS[1:]):
        for i in range(a, b):
            out.append(pa + (pb - pa) * (i - a) / (b - a))
    out.append(WAYPOINTS[-1][1])
    return out


def main():
    cs = closes()
    bars = []
    for i, c in enumerate(cs):
        exact = any(i == w for w, _ in WAYPOINTS)
        close = round(c + (0 if exact else WAVE[i % len(WAVE)]), 2)
        open_ = bars[-1]["close"] if bars else close + 20
        high = round(max(open_, close) + UP_WICK[i % len(UP_WICK)], 2)
        low = round(min(open_, close) - DOWN_WICK[i % len(DOWN_WICK)], 2)
        bars.append({"time": START + i * TF, "open": open_, "high": high, "low": low, "close": close})
    # Equal highs above: two swing highs a few dollars apart.
    bars[50]["high"] = 85_300.0
    bars[62]["high"] = 85_296.0
    for i in (48, 49, 51, 52, 60, 61, 63, 64):
        bars[i]["high"] = min(bars[i]["high"], max(bars[i]["open"], bars[i]["close"]) + 3)
    # Equal lows, then the sweep candle: a long wick under them, closing back above.
    bars[95]["low"] = 84_602.0
    bars[118]["low"] = 84_598.0
    bars[105]["high"] = 85_060.0
    bars[140].update(low=84_520.0, close=84_690.0)
    bars[141]["open"] = 84_690.0
    # The entry candle and the target candle.
    bars[174]["high"] = 85_405.0
    for b in bars:
        b["high"] = max(b["high"], b["open"], b["close"])
        b["low"] = min(b["low"], b["open"], b["close"])
    trade = {"buy": True, "entry_index": 150, "exit_index": 174, "entry": 84_980.0, "digits": 2}
    review = {
        "symbol": "BTCUSD", "isBuy": True, "openTime": START + 150 * TF + 120, "closeTime": START + 174 * TF + 300,
        "entry": 84_980.0, "exit": 85_400.0, "stop": 84_780.0, "targets": [85_400.0],
        "partials": [{"time": START + 160 * TF + 200, "price": 85_120.0}],
        "stopChanges": [{"time": START + 160 * TF + 200, "price": 84_980.0}],
        "net": 138.62,
    }
    old = json.loads(OUT.read_text()) if OUT.exists() else {}
    doc = {"about": "Written by tools/make_review_fixture.py; 'expected' by the gd-core test market_review::tests (GD_UPDATE_FIXTURES=1).",
           "bars": bars, "trade": trade, "review": review, "expected": old.get("expected")}
    OUT.write_text(json.dumps(doc, indent=1) + "\n")
    print(f"{len(bars)} candles -> {OUT}")


if __name__ == "__main__":
    main()
