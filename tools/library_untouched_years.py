#!/usr/bin/env python3
"""Do the strategy library's good results hold on years they were never picked on?

`strategy_library_results.json` calls 89 cells (strategy, market, timeframe)
"holds", none of them proven: gold and the indices were tested from 2024 or
April 2025, mostly one long gold rise. The tick archive goes back to 2009.

Everything here was fixed before the first run:

  Cells   verdict "holds", at least 50 trades, profit factor above 1.15, a
          market in the archive, and a tested span that starts in 2024 or
          later. Taken as written, nothing re-tuned.
  Years   from the start of the archive (2017 for bitcoin) to the day the
          cell's own tested span starts.
  Costs   the archive's real bid and ask (bitcoin's archive has no spread: 17
          dollars, its median at the broker) and the market's default swap.
  Pass    all of: the shipped evidence gate (at least 50 trades, net above 0,
          profit factor 1.10 or more, two thirds of years up); net above 0
          before 2018 as well, since an older study may have looked at 2018
          on; and better than CONTROL.
  Proven  a pass whose average trade is also more than Z standard errors above
          0, Z being the 5% level after as many tries as there are cells.
  CONTROL the same side, held as long, on the same risk, but entered at every
          hour of the same year: what the market's drift alone paid.

    python tools/library_untouched_years.py run    --ticks TALYON-TICKS --store ~/tick-archive --market XAUUSD
    python tools/library_untouched_years.py report --store ~/tick-archive

A cell that passes is then tried on a market the library never had, same rules
and same pass test (`run --confirm`, `report --confirm`): fixed before that run,
the one bitcoin pass on ether since 2017, at a 1 dollar spread.

`run` keeps each cell's trades in build/untouched/ and carries on where it
stopped. The store allows one replay at a time.
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import queue
import subprocess
import sys
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
from statistics import NormalDist

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
RULES = ROOT / "crates/talyon-core/src/rules"
OUT = ROOT / "build/untouched"
MARKETS = {"XAUUSD": "2009-01-01", "GER40": "2010-11-01", "NAS100": "2010-11-01", "BTCUSD": "2017-08-01", "ETHUSD": "2017-08-01",
           "USDJPY": "2009-01-01", "XAGUSD": "2009-01-01",
           "SPX500": "2010-11-01"}
SPREAD = {"BTCUSD": 17.0, "ETHUSD": 1.0}
CONFIRM = [dict(strategy="lib_turtle55_intraday", symbol="ETHUSD", tf="H1", seen_trades=0, seen_pf=0.0,
                until=dt.datetime(2026, 11, 1, tzinfo=dt.timezone.utc).timestamp()),
           # Gold's one pass, on silver: fixed 23 Dec 2026 before the run.
           dict(strategy="lib_breakout_confirmed_runner", symbol="XAGUSD", tf="H4", seen_trades=0, seen_pf=0.0,
                until=dt.datetime(2026, 11, 1, tzinfo=dt.timezone.utc).timestamp()),
           # The two passes among the offered rows, on the markets SECOND names.
           dict(strategy="lib_bos_trend_runner", symbol="XAGUSD", tf="H4", seen_trades=0, seen_pf=0.0,
                until=dt.datetime(2026, 11, 1, tzinfo=dt.timezone.utc).timestamp()),
           dict(strategy="lib_bos_choch_runner", symbol="ETHUSD", tf="H1", seen_trades=0, seen_pf=0.0,
                until=dt.datetime(2026, 11, 1, tzinfo=dt.timezone.utc).timestamp())]
LEAD = {"M5": 40, "M15": 60, "M30": 90, "H1": 150, "H4": 450, "D1": 900}
# The two strategies trading by themselves on the live account that the cells
# above leave out. Same rules, same pass; fixed on 23 Dec 2026 before the run.
LIVE = [dict(strategy="lib_turtle_runner", symbol="USDJPY", tf="H4", seen_trades=0, seen_pf=0.0,
             until=dt.datetime(2018, 1, 1, tzinfo=dt.timezone.utc).timestamp()),
        dict(strategy="lib_weekly_failed_break", symbol="XAUUSD", tf="H4", seen_trades=0, seen_pf=0.0,
             until=dt.datetime(2024, 1, 1, tzinfo=dt.timezone.utc).timestamp())]
NOV = dt.datetime(2026, 11, 1, tzinfo=dt.timezone.utc).timestamp()
# The daily setups, whose own test already had 9 to 21 years, so none are unseen: what
# is new is the archive's real bid and ask, the pass test and CONTROL. Fixed on
# 23 Dec 2026 before the run; a pass is then tried once on GER40, or ether for bitcoin.
DAILY = [dict(strategy=s, symbol=m, tf="D1", seen_trades=0, seen_pf=pf, until=NOV)
         for s, m, pf in (("lib_connors_rsi2", "SPX500", 1.69), ("lib_connors_rsi2", "NAS100", 1.24),
                          ("lib_connors_rsi2_long_d1", "SPX500", 1.34), ("lib_connors_rsi2_long_d1", "NAS100", 1.30),
                          ("lib_three_red_days_d1", "SPX500", 1.43), ("lib_three_red_days_d1", "NAS100", 1.17),
                          ("lib_ibs_reversion_d1", "SPX500", 1.71), ("lib_ibs_reversion_d1", "NAS100", 1.59),
                          ("lib_btc_donchian_20_10_d1", "BTCUSD", 4.35))]
# The daily rules that passed, on the market named above for them.
CONFIRM += [dict(strategy=x, symbol="GER40", tf="D1", seen_trades=0, seen_pf=0.0, until=NOV)
            for x in ("lib_connors_rsi2_long_d1", "lib_connors_rsi2", "lib_three_red_days_d1", "lib_ibs_reversion_d1")]
# What a pass among `--offered` is tried on next, fixed on 23 Dec 2026 before that run.
SECOND = {"XAUUSD": "XAGUSD", "GER40": "NAS100", "BTCUSD": "ETHUSD"}
FX = {"EURUSD", "GBPUSD", "USDJPY", "USDCHF", "USDCAD", "AUDUSD", "NZDUSD"}
START = dt.datetime(2024, 1, 1, tzinfo=dt.timezone.utc).timestamp() - 7 * 86_400
OLD = dt.datetime(2018, 1, 1, tzinfo=dt.timezone.utc).timestamp()


def cells() -> list[dict]:
    if "--confirm" in sys.argv:
        return CONFIRM
    if "--live" in sys.argv:
        return LIVE
    if "--offered" in sys.argv:
        return offered()
    if "--daily" in sys.argv:
        return DAILY
    return held()


def offered() -> list[dict]:
    """The rows the app offers (`MarketResult::is_offered`) that no other list here runs and that have earlier years.

    Mostly rows with too few trades for `held`. Same rules, same pass; fixed on 23 Dec 2026 before the run.
    """
    done = {(c["strategy"], c["symbol"], c["tf"]) for c in held() + LIVE}
    res = json.loads((RULES / "strategy_library_results.json").read_text(encoding="utf-8"))["results"]
    lib = json.loads((RULES / "strategy_library.json").read_text(encoding="utf-8"))
    out = []
    for s in lib if isinstance(lib, list) else lib["strategies"]:
        for m in res.get(s["id"], []):
            fx, w = m["symbol"] in FX, m.get("walk_forward") or {}
            listed = m["symbol"] in s["markets"] if s.get("markets") else not fx
            if ((listed or (fx and s.get("fx_majors"))) and m["timeframe"] in (s.get("timeframes") or [s["timeframe"]])
                    and m["verdict"] == "holds" and m["trades"] >= 20 and m["profit_factor"] >= 1.15
                    and w.get("training_r", 0) > 0 and w.get("holdout_r", 0) > 0 and w.get("holdout_trades", 0) >= 5
                    and m["symbol"] in SECOND and m["from"] >= START
                    and (s["id"], m["symbol"], m["timeframe"]) not in done):
                out.append(dict(strategy=s["id"], symbol=m["symbol"], tf=m["timeframe"], until=m["from"],
                                seen_trades=m["trades"], seen_pf=m["profit_factor"]))
    return out


def held() -> list[dict]:
    res = json.loads((RULES / "strategy_library_results.json").read_text(encoding="utf-8"))["results"]
    return [dict(strategy=k, symbol=m["symbol"], tf=m["timeframe"], until=m["from"], seen_trades=m["trades"],
                 seen_pf=m["profit_factor"])
            for k, v in res.items() for m in v
            if m["verdict"] == "holds" and m["trades"] >= 50 and m["profit_factor"] > 1.15
            and m["symbol"] in MARKETS and m["symbol"] != "ETHUSD" and m["from"] >= START]


def day(t: float) -> str:
    return f"{dt.datetime.fromtimestamp(t, tz=dt.timezone.utc):%Y-%m-%d}"


def run(ticks: str, store: str, market: str, tf: str | None) -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    groups: dict[tuple, list[dict]] = {}
    for c in cells():
        if c["symbol"] == market and tf in (None, c["tf"]):
            groups.setdefault((c["tf"], day(c["until"])), []).append(c)
    for (t, until), cs in sorted(groups.items()):
        legs = [dict(strategy=c["strategy"], symbol=market, tf=t, **({"spread": SPREAD[market]} if market in SPREAD else {}))
                for c in cs]
        f = OUT / f"legs_{market}_{t}.json"
        f.write_text(json.dumps({"from": MARKETS[market], "to": until, "costs": True, "start_balance": 100000,
                                 "risk_pct": 0.5, "account_currency": "USD" if market != "GER40" else "EUR",
                                 "cache": str(OUT), "legs": legs}))
        print(f"{market} {t} to {until}: {len(legs)} cells", flush=True)
        r = subprocess.run([ticks, "portfolio", "--store", store, "--legs", str(f)], stdout=subprocess.DEVNULL)
        if r.returncode:
            sys.exit(r.returncode)


def run_split(ticks: str, stores: list[str], market: str, tf: str | None, out: Path, markup_bars: int | None,
              years: int = 2) -> None:
    """`run`, in stretches of `years` replayed side by side, one process per store.

    One replay of 15 years slows down as its history grows. Each stretch has
    LEAD days before it for the replay's warm-up candles and 90 days after it,
    so a trade opened near its end still closes; a trade belongs to the stretch it was entered in.
    """
    out.mkdir(parents=True, exist_ok=True)
    free: queue.Queue[str] = queue.Queue()
    for s in stores:
        free.put(s)
    for t, until in sorted({(c["tf"], c["until"]) for c in cells() if c["symbol"] == market and tf in (None, c["tf"])}):
        cs = [c for c in cells() if (c["symbol"], c["tf"], c["until"]) == (market, t, until)]
        cs = [c for c in cs if not (out / f"{market}_{t}_{c['strategy']}.json").exists()]
        if not cs:
            continue
        end = dt.datetime.fromtimestamp(until, tz=dt.timezone.utc)
        edges = [dt.datetime.fromisoformat(MARKETS[market] + "T00:00:00+00:00")]
        while edges[-1] < end:
            edges.append(min(end, edges[-1].replace(year=edges[-1].year + years)))

        def stretch(k: int) -> list[dict]:
            a, b = edges[k], edges[k + 1]
            # GER40 holds nothing from mid 2020 to late 2023: no ticks, no trades.
            held = [f.stem for f in (Path(stores[0]) / market).glob("*.ticks")]
            if not any(f"{a:%Y-%m-%d}" <= d < f"{b:%Y-%m-%d}" for d in held):
                print(f"{market} {t} {a:%Y-%m-%d}: no ticks held", flush=True)
                return [[] for _ in cs]
            part = out / "parts" / f"{market}_{t}_{a:%Y%m%d}"
            part.mkdir(parents=True, exist_ok=True)
            f = part / "legs.json"
            legs = json.dumps({"from": day(a.timestamp() - (LEAD[t] * 86_400 if k else 0)), "to": day(min(until, b.timestamp() + 90 * 86_400)),
                                     "costs": True, "start_balance": 100000, "risk_pct": 0.5,
                                     "account_currency": "USD" if market != "GER40" else "EUR", "cache": str(part),
                                     **({"markup_bars": markup_bars} if markup_bars else {}),
                                     "legs": [dict(strategy=c["strategy"], symbol=market, tf=t,
                                                   **({"spread": SPREAD[market]} if market in SPREAD else {})) for c in cs]})
            # The replay reuses a leg by its name alone: not one from other settings or an older build.
            same, built = f.exists() and f.read_text() == legs, Path(ticks).stat().st_mtime
            for c in cs:
                old = part / f"{market}_{t}_{c['strategy']}.json"
                if old.exists() and not (same and old.stat().st_mtime > built):
                    old.unlink()
            f.write_text(legs)
            s = free.get()
            try:
                p = subprocess.run([ticks, "portfolio", "--store", s, "--legs", str(f)], capture_output=True, text=True)
            finally:
                free.put(s)
            if p.returncode:
                raise RuntimeError(f"{part.name}: {p.stderr[-500:]}")
            print(f"{part.name} done", flush=True)
            got = [json.loads((part / f"{market}_{t}_{c['strategy']}.json").read_text())["trades"] for c in cs]
            return [[x for x in g if a.timestamp() <= x["entered"] < b.timestamp()] for g in got]

        with ThreadPoolExecutor(len(stores)) as pool:
            parts = list(pool.map(stretch, range(len(edges) - 1)))
        for i, c in enumerate(cs):
            tr = [x for p in parts for x in p[i]]
            (out / f"{market}_{t}_{c['strategy']}.json").write_text(json.dumps({"trades": tr}))
            print(f"{market} {t} {c['strategy']}: {len(tr)} trades, {sum(x['r'] for x in tr):+.1f} R", flush=True)


def hourly(store: Path, market: str):
    """(time, close) by hour for the control, from the exported minutes."""
    m = np.memmap(OUT / f"{market}.f64", dtype="f8", mode="r").reshape(-1, 11)
    h = m[:, 0].astype(np.int64) // 3600
    e = np.r_[np.flatnonzero(h[1:] != h[:-1]), len(h) - 1]
    return h[e] * 3600 + 3600, np.array(m[e, 4])


def control(trades: list[dict], ts: np.ndarray, px: np.ndarray) -> np.ndarray:
    years = np.array([dt.datetime.fromtimestamp(int(t), tz=dt.timezone.utc).year for t in ts])
    span = {y: (int(np.argmax(years == y)), int(len(years) - np.argmax(years[::-1] == y))) for y in np.unique(years)}
    memo, out = {}, []
    for t in trades:
        y = dt.datetime.fromtimestamp(t["entered"], tz=dt.timezone.utc).year
        hold = max(1, round((t["exited"] - t["entered"]) / 3600))
        if (y, hold) not in memo:
            a, b = span[y]
            j = np.minimum(np.searchsorted(ts, ts[a:b] + hold * 3600), len(px) - 1)
            # As a share of price: the level moves a long way inside a year.
            memo[y, hold] = float(np.mean(px[j] / px[a:b] - 1.0))
        side = 1 if str(t["side"]).lower() == "buy" else -1
        out.append(side * memo[y, hold] * t["entry"] / t["risk"])
    return np.array(out)


def report(store: Path) -> tuple[list[dict], int]:
    sys.path.insert(0, str(ROOT / "tools"))
    import train_per_market_mtf as tm

    todo = cells()
    # The offered rows come after all the others, so they answer for every try.
    tries = len(todo) + (len(held() + LIVE + CONFIRM) if "--offered" in sys.argv else
                         len(held() + LIVE + CONFIRM + offered()) if "--daily" in sys.argv else 0)
    z = NormalDist().inv_cdf(1 - 0.05 / tries)
    price = {m: hourly(store, m) for m in {c["symbol"] for c in todo} if (OUT / f"{m}.f64").exists()}
    rows = []
    for c in todo:
        p = OUT / f"{c['symbol']}_{c['tf']}_{c['strategy']}.json"
        if not p.exists() or c["symbol"] not in price:
            print(f"NOT RUN {p.name}")
            continue
        tr = [t for t in json.loads(p.read_text())["trades"] if t["entered"] < c["until"]]
        r = np.array([t["r"] for t in tr])
        year = np.array([dt.datetime.fromtimestamp(t["exited"], tz=dt.timezone.utc).year for t in tr])
        folds = [dict(calls=int((year == y).sum()), net_r=float(r[year == y].sum()),
                      gross_win=float(r[(year == y) & (r > 0)].sum()), gross_loss=float(-r[(year == y) & (r <= 0)].sum()))
                 for y in sorted(set(year))]
        ok, why = tm.gate(0, 0, 0, [], folds) if folds else (False, "no trades")
        old = float(r[np.array([t["exited"] for t in tr]) < OLD].sum()) if len(r) else 0.0
        ctl = float(control(tr, *price[c["symbol"]]).mean()) if len(r) else 0.0
        mean, se = (float(r.mean()), float(r.std(ddof=1) / len(r) ** .5)) if len(r) > 1 else (0.0, float("inf"))
        passed = ok and old > 0 and mean > ctl
        if ok and not passed:
            why = "lost before 2018" if old <= 0 else "no better than drift"
        loss = sum(f["gross_loss"] for f in folds)
        rows.append(dict(strategy=c["strategy"], symbol=c["symbol"], timeframe=c["tf"], until=day(c["until"]), cell=f"{c['symbol']} {c['tf']} {c['strategy']}", trades=len(r), net=float(r.sum()), mean=mean,
                         t=mean / se, pf=sum(f["gross_win"] for f in folds) / loss if loss else 0.0,
                         years=f"{sum(f['net_r'] > 0 for f in folds)}/{len(folds)}", before_2018=old, control=ctl,
                         seen_pf=c["seen_pf"], passed=passed, proven=passed and mean / se > z, why="" if passed else why))
    rows.sort(key=lambda x: -x["t"])
    print(f"{len(rows)} of {len(todo)} cells run; proven needs t above {z:.2f}\n")
    for x in rows:
        print(f"{x['cell']:<48} {x['trades']:>5} trades {x['net']:+8.1f}R  each {x['mean']:+.3f} (drift {x['control']:+.3f})  "
              f"PF {x['pf']:.2f} (was {x['seen_pf']:.2f})  t {x['t']:+.1f}  years {x['years']:>5}  "
              f"{'PROVEN' if x['proven'] else 'PASS' if x['passed'] else 'fail: ' + x['why']}")
    (OUT / ("confirm.json" if "--confirm" in sys.argv else "live.json" if "--live" in sys.argv else
            "offered.json" if "--offered" in sys.argv else "daily.json" if "--daily" in sys.argv else "report.json")).write_text(json.dumps(rows, indent=1))
    return rows, len(todo)


def emit(store: Path) -> None:
    """Write what the app reads, with the live and offered rows; only when every cell and those have run."""
    rows, want = report(store)
    if len(rows) != want:
        sys.exit("not every cell has run: nothing written")
    for name, todo in (("live", LIVE), ("offered", offered())):
        f = OUT / f"{name}.json"
        if not f.exists() or len(extra := json.loads(f.read_text(encoding="utf-8"))) != len(todo):
            sys.exit(f"run `report --{name}` first: nothing written")
        rows = rows + extra
    out = [dict(strategy=x["strategy"], symbol=x["symbol"], timeframe=x["timeframe"], to=x["until"], trades=x["trades"],
                total_r=round(x["net"], 2), profit_factor=round(x["pf"], 2), passed=x["passed"],
                **{"from": MARKETS[x["symbol"]]}, **({"reason": x["why"]} if x["why"] else {}))
           for x in sorted(rows, key=lambda x: (x["strategy"], x["symbol"], x["timeframe"]))]
    (RULES / "strategy_library_older_years.json").write_text(json.dumps(out, indent=1) + "\n", encoding="utf-8")


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("what", choices=["run", "report", "list", "emit"])
    ap.add_argument("--ticks", default="talyon-ticks")
    ap.add_argument("--store", type=Path, default=Path.home() / "tick-archive")
    ap.add_argument("--market")
    ap.add_argument("--tf")
    ap.add_argument("--confirm", action="store_true")
    ap.add_argument("--live", action="store_true", help="the live account's strategies the cells leave out")
    ap.add_argument("--offered", action="store_true", help="the rows the app offers that no other list runs")
    ap.add_argument("--daily", action="store_true", help="the daily setups with a long test of their own")
    ap.add_argument("--split", nargs="+", metavar="STORE", help="run in two-year stretches, one process per store")
    ap.add_argument("--markup-bars", type=int, help="with --split: read structure from this many recent candles")
    ap.add_argument("--out", type=Path, default=OUT, help="where --split writes")
    a = ap.parse_args()
    if a.what == "list":
        for x in cells():
            print(x)
    elif a.what == "run" and a.split:
        run_split(a.ticks, a.split, a.market, a.tf, a.out, a.markup_bars)
    elif a.what == "run":
        run(a.ticks, str(a.store), a.market, a.tf)
    elif a.what == "emit":
        emit(a.store)
    else:
        report(a.store)
