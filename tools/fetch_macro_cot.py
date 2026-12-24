"""Fetches public-domain macro rates (FRED) and CFTC Commitments of Traders (COT).

Sources (public domain, no API key required):
  - FRED CSV endpoints (`fred.stlouisfed.org/graph/fredgraph.csv?id=<SERIES>`)
    for major central bank policy rates (FEDFUNDS, ECBDFR, IUDSOIA, IRSTCI01JPM156N,
    IRSTCI01AUM156N, IRSTCI01CAM156N, IRSTCI01CHM156N).
  - CFTC Public Reporting SODA API (`publicreporting.cftc.gov/resource/6dca-aqww.json`,
    Legacy Futures-Only Disaggregated/FX/Metals/Indices) for net speculative
    non-commercial positioning.

Usage:
  python tools/fetch_macro_cot.py --out data/macro
"""

from __future__ import annotations

import argparse
import csv
import datetime as dt
import io
import json
import urllib.request
from pathlib import Path

AGENT = {"User-Agent": "GoldDeskResearch/1.0"}

FRED_SERIES = {
    "USD": "FEDFUNDS",
    "EUR": "ECBDFR",
    "GBP": "IUDSOIA",
    "JPY": "IRSTCI01JPM156N",
    "AUD": "IRSTCI01AUM156N",
    "CAD": "IRSTCI01CAM156N",
    "CHF": "IRSTCI01CHM156N",
}

# The start of the CFTC's market name, up to " - EXCHANGE". Matched whole: "GOLD" alone also
# finds micro gold and a crypto gold token, which are different traders.
CFTC_MARKETS = {
    "XAUUSD": "GOLD",
    "EURUSD": "EURO FX",
    "GBPUSD": "BRITISH POUND",
    "USDJPY": "JAPANESE YEN",
    "AUDUSD": "AUSTRALIAN DOLLAR",
    "USDCAD": "CANADIAN DOLLAR",
    "SPX500": "E-MINI S&P 500",
    "NAS100": "NASDAQ MINI",
    "BTCUSD": "BITCOIN",
}


def fetch_text(url: str, timeout: int = 20) -> str:
    req = urllib.request.Request(url, headers=AGENT)
    with urllib.request.urlopen(req, timeout=timeout) as resp:
        return resp.read().decode("utf-8", errors="replace")


def fetch_fred_rates() -> dict[str, dict[str, object]]:
    out: dict[str, dict[str, object]] = {}
    for ccy, series in FRED_SERIES.items():
        url = f"https://fred.stlouisfed.org/graph/fredgraph.csv?id={series}"
        try:
            text = fetch_text(url)
            rows = list(csv.reader(io.StringIO(text)))
            valid = [(d, float(v)) for d, v in rows[1:] if v and v != "."]
            if valid:
                last_date, last_val = valid[-1]
                out[ccy] = {
                    "series": series,
                    "latest_date": last_date,
                    "rate_pct": last_val,
                    "observations": len(valid),
                }
        except Exception as exc:
            out[ccy] = {"series": series, "error": str(exc)}
    return out


def fetch_cftc_cot(limit: int = 500) -> dict[str, list[dict[str, object]]]:
    url = (
        "https://publicreporting.cftc.gov/resource/6dca-aqww.json"
        f"?$order=report_date_as_yyyy_mm_dd%20DESC&$limit={limit}"
    )
    raw = json.loads(fetch_text(url))
    out: dict[str, list[dict[str, object]]] = {sym: [] for sym in CFTC_MARKETS}
    for row in raw:
        name = str(row.get("market_and_exchange_names", "")).upper()
        for sym, needle in CFTC_MARKETS.items():
            if name.split(" - ")[0].strip() == needle and len(out[sym]) < 26:
                longs = int(float(row.get("noncomm_positions_long_all") or 0))
                shorts = int(float(row.get("noncomm_positions_short_all") or 0))
                oi = int(float(row.get("open_interest_all") or 0))
                out[sym].append(
                    {
                        "date": str(row.get("report_date_as_yyyy_mm_dd", ""))[:10],
                        "market": name,
                        "noncomm_long": longs,
                        "noncomm_short": shorts,
                        "noncomm_net": longs - shorts,
                        "open_interest": oi,
                    }
                )
    return out


def main() -> None:
    parser = argparse.ArgumentParser(description="Fetch public FRED rates and CFTC COT positioning.")
    parser.add_argument("--out", default="data/macro", help="Output directory")
    args = parser.parse_args()
    out_dir = Path(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    now = dt.datetime.now(dt.timezone.utc).isoformat()
    rates = fetch_fred_rates()
    (out_dir / "fred_rates.json").write_text(
        json.dumps({"fetched_utc": now, "rates": rates}, indent=2), encoding="utf-8"
    )
    try:
        cot = fetch_cftc_cot()
    except Exception as exc:
        cot = {"error": str(exc)}
    (out_dir / "cftc_cot.json").write_text(
        json.dumps({"fetched_utc": now, "cot": cot}, indent=2), encoding="utf-8"
    )
    print(f"wrote {out_dir / 'fred_rates.json'} and {out_dir / 'cftc_cot.json'}")


if __name__ == "__main__":
    main()
