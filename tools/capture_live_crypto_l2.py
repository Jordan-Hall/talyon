#!/usr/bin/env python3
"""Zero-Cost Live Multi-Venue Crypto L2 Orderbook & Trade Capture for Talyon `L2HftScorer`.

Connects to FREE public exchange WebSockets (ZERO API keys, ZERO paid CME/COMEX data):
  1. Coinbase Advanced Trade (`wss://advanced-trade-ws.coinbase.com`): `level2` + `market_trades` (`BTC-USD`)
  2. Kraken v2 (`wss://ws.kraken.com/v2`): `book` (depth=25) + `trade` (`BTC/USD`)
  3. Binance (`wss://stream.binance.com:9443/stream`): `btcusdt@depth@100ms` + `btcusdt@aggTrade`
     (plus initial REST depth snapshot, gracefully skipped if geo-restricted)

Writes the EXACT JSONL format (`{"v":"coinbase"|"kraken"|"binance","t":unix_ms,"m":raw_text}`)
ingested natively by `talyon-orderflow/examples/record_l2_features.rs` -> `tools/train_l2_hft.py`!
"""
from __future__ import annotations

import argparse
import asyncio
import json
import time
import urllib.request
from pathlib import Path

import websockets


async def capture_coinbase(duration_s: float, q: asyncio.Queue, stats: dict):
    url = "wss://advanced-trade-ws.coinbase.com"
    deadline = time.time() + duration_s
    try:
        async with websockets.connect(url, max_size=8_000_000, ping_interval=20) as ws:
            await ws.send(json.dumps({"type": "subscribe", "product_ids": ["BTC-USD"], "channel": "level2"}))
            await ws.send(json.dumps({"type": "subscribe", "product_ids": ["BTC-USD"], "channel": "market_trades"}))
            while time.time() < deadline:
                try:
                    msg = await asyncio.wait_for(ws.recv(), timeout=2.0)
                    if isinstance(msg, bytes):
                        msg = msg.decode("utf-8", errors="ignore")
                    await q.put(("coinbase", int(time.time() * 1000), msg))
                    stats["coinbase"] += 1
                except asyncio.TimeoutError:
                    continue
    except Exception as e:
        print(f"  [coinbase] stopped: {e}")


async def capture_kraken(duration_s: float, q: asyncio.Queue, stats: dict):
    url = "wss://ws.kraken.com/v2"
    deadline = time.time() + duration_s
    try:
        async with websockets.connect(url, max_size=8_000_000, ping_interval=20) as ws:
            await ws.send(json.dumps({"method": "subscribe", "params": {"channel": "book", "symbol": ["BTC/USD"], "depth": 25}}))
            await ws.send(json.dumps({"method": "subscribe", "params": {"channel": "trade", "symbol": ["BTC/USD"]}}))
            while time.time() < deadline:
                try:
                    msg = await asyncio.wait_for(ws.recv(), timeout=2.0)
                    if isinstance(msg, bytes):
                        msg = msg.decode("utf-8", errors="ignore")
                    await q.put(("kraken", int(time.time() * 1000), msg))
                    stats["kraken"] += 1
                except asyncio.TimeoutError:
                    continue
    except Exception as e:
        print(f"  [kraken] stopped: {e}")


async def capture_binance(duration_s: float, q: asyncio.Queue, stats: dict):
    deadline = time.time() + duration_s
    # Try global then US public endpoint
    endpoints = [
        ("https://api.binance.com/api/v3/depth?symbol=BTCUSDT&limit=100",
         "wss://stream.binance.com:9443/stream?streams=btcusdt@depth@100ms/btcusdt@aggTrade"),
        ("https://api.binance.us/api/v3/depth?symbol=BTCUSDT&limit=100",
         "wss://stream.binance.us:9443/stream?streams=btcusdt@depth@100ms/btcusdt@aggTrade"),
    ]
    for rest_url, ws_url in endpoints:
        try:
            async with websockets.connect(ws_url, max_size=8_000_000, ping_interval=20, open_timeout=6) as ws:
                # Fetch REST snapshot once WS is live
                try:
                    req = urllib.request.Request(rest_url, headers={"User-Agent": "Mozilla/5.0"})
                    with urllib.request.urlopen(req, timeout=6) as r:
                        snap_txt = r.read().decode("utf-8")
                    await q.put(("binance", int(time.time() * 1000), snap_txt))
                    stats["binance"] += 1
                except Exception:
                    pass
                while time.time() < deadline:
                    try:
                        msg = await asyncio.wait_for(ws.recv(), timeout=2.0)
                        if isinstance(msg, bytes):
                            msg = msg.decode("utf-8", errors="ignore")
                        await q.put(("binance", int(time.time() * 1000), msg))
                        stats["binance"] += 1
                    except asyncio.TimeoutError:
                        continue
                return
        except Exception:
            continue
    print("  [binance] skipped (geo-restricted or unreachable; Coinbase + Kraken active)")


async def run_capture(duration_s: float, out_path: Path):
    q: asyncio.Queue = asyncio.Queue()
    stats = {"coinbase": 0, "kraken": 0, "binance": 0}
    out_path.parent.mkdir(parents=True, exist_ok=True)
    f = out_path.open("w", encoding="utf-8")

    async def writer():
        while True:
            item = await q.get()
            if item is None:
                break
            v, t, m = item
            f.write(json.dumps({"v": v, "t": t, "m": m}, separators=(",", ":")) + "\n")

    w_task = asyncio.create_task(writer())
    print(f"Capturing live FREE 3-venue BTC L2 orderbook + trades for {duration_s:.0f}s -> {out_path} ...")
    await asyncio.gather(
        capture_coinbase(duration_s, q, stats),
        capture_kraken(duration_s, q, stats),
        capture_binance(duration_s, q, stats),
    )
    await q.put(None)
    await w_task
    f.close()
    total = sum(stats.values())
    print(f"Captured {total} live L2/trade messages: {stats} ({out_path.stat().st_size / 1e6:.2f} MB)")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seconds", type=float, default=90.0)
    ap.add_argument("--out", type=Path, default=Path("build/live_btc_l2_capture.jsonl"))
    args = ap.parse_args()
    asyncio.run(run_capture(args.seconds, args.out))


if __name__ == "__main__":
    main()
