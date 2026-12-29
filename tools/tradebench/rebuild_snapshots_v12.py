#!/usr/bin/env python3
"""TradeBench v1.2 data fix: rebuild the Track 3A/3B/4 snapshots with correctly named features.

v1.0-v1.1 took columns of `X50` by position under the wrong names (`z.r1` was tick activity, `z.rsi` a
5-minute return, and so on), so the numbers did not describe the `tape6` chart beside them. This keeps
every question, bar and outcome, and recomputes only what the model is shown, using the builder that
Track 2 already uses (`build_universal_16f`). It also adds a larger entry track (600 bars, 2024-2026).

The old packs, keys and answers are moved to `build/tradebench_v1_1_mislabelled/`; answers given to
the old snapshots cannot be scored against the new ones.
"""
from __future__ import annotations

import json
import pathlib
import shutil
import sys
import time
from typing import Any

import numpy as np

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
sys.path.insert(0, str(ROOT / "tools" / "tradebench"))

import gauntlet_v1 as gv1  # noqa: E402
import train_nexus_v5 as nv5  # noqa: E402
import train_nexus_v6 as nv6  # noqa: E402
from snapshots import LEGEND, Snapshots, check  # noqa: E402

V1 = ROOT / "build" / "tradebench_v1"
WF = ROOT / "build" / "tradebench_wf6yr"
OLD = ROOT / "build" / "tradebench_v1_1_mislabelled"
YEARS = range(2021, 2027)
EXT_PER_MARKET = 60
def dump(path: pathlib.Path, doc: Any) -> None:
    path.write_text(json.dumps(doc, separators=(",", ":")), encoding="utf-8")


def load(path: pathlib.Path) -> Any:
    return json.loads(path.read_text(encoding="utf-8"))


def archive() -> None:
    if OLD.exists():
        return
    (OLD / "tradebench_v1").mkdir(parents=True)
    (OLD / "tradebench_wf6yr").mkdir(parents=True)
    for p in (gv1.PACK_PATH, gv1.KEY_PATH, V1 / "tradebench_v1_report.json", V1 / "responses"):
        shutil.move(str(p), str(OLD / "tradebench_v1" / p.name))
    for p in [*WF.glob("wf_pack_*.json"), WF / "wf6yr_private_key.json", WF / "wf6yr_report.json", WF / "responses"]:
        shutil.move(str(p), str(OLD / "tradebench_wf6yr" / p.name))


def rebuild_gauntlet(sn: Snapshots) -> set[tuple[str, int]]:
    pack = load(OLD / "tradebench_v1" / gv1.PACK_PATH.name)
    keydoc = load(OLD / "tradebench_v1" / gv1.KEY_PATH.name)
    by_id = {k["id"]: k for k in keydoc["keys"]}
    used = set()
    for it in pack["items"]:
        k = by_id[it["id"]]
        if "snap" in it:
            it["snap"] = k["snap"] = sn.snap(k["symbol"], k["hkey"], k["ts"])
            used.add((k["symbol"], int(k["ts"])))
    check("Track 3A/3B", [it["snap"] for it in pack["items"] if "snap" in it])
    pack["benchmark"] = "Talyon-TradeBench v1.2"
    pack["feature_legend"] = LEGEND
    keydoc["benchmark"] = "Talyon-TradeBench v1.2 PRIVATE KEY"
    dump(gv1.PACK_PATH, pack)
    dump(gv1.KEY_PATH, keydoc)
    return used


def rebuild_wf(sn: Snapshots) -> None:
    hkey = dict(gv1.MARKETS_10)
    keys = {k["id"]: k for k in load(OLD / "tradebench_wf6yr" / "wf6yr_private_key.json")["keys"]}
    snaps = []
    for y in YEARS:
        pack = load(OLD / "tradebench_wf6yr" / f"wf_pack_{y}.json")
        for it in pack["items"]:
            k = keys[it["id"]]
            it["snap"] = sn.snap(k["symbol"], hkey[k["symbol"]], k["ts"])
            snaps.append(it["snap"])
        pack["feature_legend"] = LEGEND
        dump(WF / f"wf_pack_{y}.json", pack)
    check("Track 4", snaps)
    shutil.copy(OLD / "tradebench_wf6yr" / "wf6yr_private_key.json", WF / "wf6yr_private_key.json")


def build_extended(sn: Snapshots, used: set[tuple[str, int]]) -> None:
    """600 evenly spaced 2024-2026 bars, away from Track 3 bars, chosen without looking at outcomes."""
    macro = ROOT / "data" / "macro"
    vix, tnx = nv6.fetch_macro_daily("^VIX", macro), nv6.fetch_macro_daily("^TNX", macro)
    rows = []
    for mi, (sym, hkey) in enumerate(gv1.MARKETS_10):
        spec = nv5.HORIZON_SPECS[hkey]
        hz = int(spec["horizon"])
        ds = nv6.build_nexus_v6_dataset(sym, nv5.find_f64_path(sym, nv6.SEARCH_DIRS), spec, vix, tnx)
        lr, sr, lr2, sr2, ts = ds[4], ds[5], ds[6], ds[7], ds[8]
        yr = np.array([time.gmtime(int(t)).tm_year for t in ts])
        u = np.flatnonzero(yr >= 2024)
        taken = np.flatnonzero(np.isin(ts, [t for s, t in used if s == sym]))
        _, pos = sn.get(sym, hkey)
        step = (len(u) - 2 * hz) / EXT_PER_MARKET
        for j in range(EXT_PER_MARKET):
            i = int(u[int(hz + (j + mi / 10.0) * step)])
            while (len(taken) and np.min(np.abs(taken - i)) < hz) or int(ts[i]) not in pos:
                i += 1
            rows.append({"symbol": sym, "hkey": hkey, "ts": int(ts[i]), "year": int(yr[i]),
                         "lr_1x": round(float(lr[i]), 4), "sr_1x": round(float(sr[i]), 4),
                         "lr_2x": round(float(lr2[i]), 4), "sr_2x": round(float(sr2[i]), 4),
                         "snap": sn.snap(sym, hkey, int(ts[i]))})
    order = np.random.default_rng(20261227).permutation(len(rows))
    keys = [{"id": f"G{n:03d}", **rows[int(i)]} for n, i in enumerate(order, 1)]
    check("Track 3D", [k["snap"] for k in keys])
    dump(V1 / "extended_pack.json", {
        "benchmark": "Talyon-TradeBench v1.2 Track 3D (600 entries)", "feature_legend": LEGEND,
        "items": [{"id": k["id"], "snap": k["snap"], "allowed": ["BUY", "SELL", "WAIT"]} for k in keys]})
    dump(V1 / "extended_private_key.json", {"benchmark": "Talyon-TradeBench v1.2 Track 3D PRIVATE KEY", "keys": keys})
    print(f"  Track 3D: always BUY {sum(k['lr_1x'] for k in keys):+.1f}R, always SELL {sum(k['sr_1x'] for k in keys):+.1f}R")


def main() -> None:
    archive()
    sn = Snapshots()
    used = rebuild_gauntlet(sn)
    rebuild_wf(sn)
    build_extended(sn, used)


if __name__ == "__main__":
    main()
