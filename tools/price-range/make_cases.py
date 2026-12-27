"""Made-up candles and the bands the trainer's own Python gives for them: fixtures/price_range_cases.json.

    python tools/price-range/make_cases.py <folder with the trainer's tools/> <risk_bands_v1.json>

The trainer (tools/risk and tools/wave7 at 1011bb0 on the private t3/v10-wave7-teacher) is not in this repository, so its
folder is given. Every app checks itself against the file. No real price is in it.
"""
import hashlib, json, pathlib, sys, types
import numpy as np

trainer, model = map(pathlib.Path, sys.argv[1:3])
fake = types.ModuleType("numba")  # only makes the trainer faster
fake.njit = lambda *a, **k: a[0] if a and callable(a[0]) else (lambda f: f)
fake.prange = range
sys.modules["numba"] = fake
sys.path[:0] = [str(trainer / "tools/risk"), str(trainer / "tools/wave7")]
import rdata  # noqa: E402
import rfit  # noqa: E402

CELLS = [c for c in json.loads(model.read_text())["cells"]]
CLASS = rdata.CLASS
# market, the broker hours it trades, its price, how far it moves in an hour
KINDS = {"fx": ("EURUSD", 0, 24, 1.1, 0.0009), "metal": ("XAUUSD", 1, 24, 2400.0, 0.0022), "index": ("GER40", 8, 22, 18000.0, 0.0025), "crypto": ("BTCUSD", 0, 24, 60000.0, 0.005)}
# When the last candle ends, on the broker's clock: a payrolls Friday before the news, a Wednesday, a Friday evening, a week after the clocks change.
ENDS = {900: ["2024-06-07T14:00", "2024-03-13T09:00"], 3600: ["2024-06-07T14:00", "2024-11-08T21:00"], 14400: ["2024-05-15T12:00"], 86400: ["2024-08-14T00:00"]}


def candles(kind, tf, end, rng):
    _, first, last, price, vol = KINDS[kind]
    step = 3600 if tf > 3600 else tf
    stop = int(np.datetime64(end, "s").astype(int))
    stop -= 3600 * (3 if rdata.w7.ny_summer(np.array([stop]), True)[0] else 2)
    # Hours of the world, then what the broker's clock says: at a clock change one is skipped or comes twice.
    utc = np.arange(stop - 500 * 86400 if tf == 86400 else stop - 90 * 86400, stop, step)
    t = utc + np.where(rdata.w7.ny_summer(utc, False), 3, 2) * 3600
    day, hour = (t // 86400 + 3) % 7, t % 86400 / 3600
    if kind != "crypto":
        open_ = (day < 5) & (hour >= first) & (hour < last)
        t, utc = t[open_], utc[open_]
    hour = t % 86400 / 3600
    size = vol * np.sqrt(step / 3600) * (0.6 + 0.8 * np.exp(-((hour - 16) / 4) ** 2)) * np.exp(np.cumsum(rng.normal(0, 0.03, len(t))) * 0.3)
    c = price * np.exp(np.cumsum(rng.normal(0, 1, len(t)) * size))
    o = np.r_[price, c[:-1]] * np.exp(rng.normal(0, 0.1, len(t)) * size)
    h = np.maximum(o, c) * np.exp(np.abs(rng.normal(0, 0.5, len(t))) * size)
    l = np.minimum(o, c) * np.exp(-np.abs(rng.normal(0, 0.5, len(t))) * size)
    digits = 5 if price < 10 else 2
    b = {"tb": t, "ts": utc, "tick_count": np.round(400 * size / size.mean() * np.exp(rng.normal(0, 0.3, len(t)))) + 1.0, "median_spread": np.zeros(len(t))}
    b |= {k: np.round(v, digits) for k, v in zip("ohlc", (o, h, l, c))}
    if tf > 3600:
        b = rdata.group(b, tf)
    return {k: v[-300:] for k, v in b.items() if k != "last"}


out = []
rng = np.random.default_rng(20261227)
names = {900: "M15", 3600: "H1", 14400: "H4", 86400: "D1"}
for tf, ends in ENDS.items():
    for kind, spec in KINDS.items():
        if tf > 3600 and kind in ("metal", "index"):
            continue
        for end in ends:
            b = candles(kind, tf, end, rng)
            rdata.base_bars = lambda *_: b
            # H4 and D1 come ready made, so the trainer must not build them again.
            rdata.group, keep = (lambda x, sec: {**x, "last": np.arange(len(x["ts"]))}), rdata.group
            D = rdata.questions(spec[0], names[tf], 2 ** 40)
            rdata.group = keep
            assert len(D["ts"]) == 1 and D["bar"][0] == 299
            want = []
            for cell in (c for c in CELLS if c["tf_seconds"] == tf and c["class"] == kind):
                S = rfit.Sizes(); S.tf, S.H = names[tf], cell["hours"]; S.r = {CLASS.index(kind): (np.array(cell["w"]), cell["b"])}
                size = np.maximum(S.ridge(D), 0.02 * D["atr"])[0]
                crosses = int(rfit.cross(D, cell["hours"])[0])
                want.append([cell["hours"], *(float(q * size) for q in cell["q"][crosses]), bool(crosses)])
            out.append({"symbol": spec[0], "timeframe": names[tf], "class": kind, "now": int(b["ts"][-1]) + tf, "want": want,
                        "bars": [[int(b["ts"][i])] + [float(b[k][i]) for k in ("o", "h", "l", "c", "tick_count")] for i in range(300)]})
root = pathlib.Path(__file__).resolve().parents[2]
sha = lambda p: hashlib.sha256(p.read_bytes()).hexdigest()
text = json.dumps({"about": "Made-up candles. want: hours, half of the 50, 80 and 95% band, whether a close is ahead; from the trainer's Python.",
                   "model_sha256": sha(model), "trainer_sha256": {f.name: sha(f) for f in (trainer / "tools/risk/rdata.py", trainer / "tools/risk/rfit.py", trainer / "tools/wave7/w7data.py")}, "cases": out}, separators=(",", ":"))
(root / "fixtures/price_range_cases.json").write_text(text, newline="\n")
print(len(out), "series", sum(len(c["want"]) for c in out), "answers", len(text), "bytes")
for c in out:
    print(c["symbol"], c["timeframe"], c["want"])
