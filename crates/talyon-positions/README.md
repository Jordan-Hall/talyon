# talyon-positions

[![crates.io](https://img.shields.io/crates/v/talyon-positions.svg)](https://crates.io/crates/talyon-positions)
[![docs.rs](https://img.shields.io/docsrs/talyon-positions)](https://docs.rs/talyon-positions)
[![License: MITNC-1.0](https://img.shields.io/badge/license-MITNC--1.0-blue.svg)](https://github.com/Jordan-Hall/talyon/blob/master/LICENSE)

Talyon family: deterministic live position lifecycle (multi-stage partials, breakeven, 5-mode trailing stops, safe reverse).

## Install

```toml
[dependencies]
talyon-positions = "0.1"
```

Or use the unified umbrella SDK:

```toml
[dependencies]
talyon = "0.1"
```

## Part of the Talyon SDK family

All public crates share one version number at <https://github.com/Jordan-Hall/talyon> and pair with [`broker-wire`](https://crates.io/crates/broker-wire) (`v1.0`) for broker wire protocols:

| Crate | Purpose |
|---|---|
| [`talyon`](https://crates.io/crates/talyon) · [docs](https://docs.rs/talyon) | Unified umbrella SDK (`prelude` + feature flags + `broker-wire`) |
| [`talyon-core`](https://crates.io/crates/talyon-core) · [docs](https://docs.rs/talyon-core) | Multi-broker trading engine, risk ledger, and execution HTTP/WS runtime |
| [`talyon-pine`](https://crates.io/crates/talyon-pine) · [docs](https://docs.rs/talyon-pine) | Pine Script v4/v5/v6 compiler, VM, 50+ TA indicators, and backtester |
| [`talyon-studies`](https://crates.io/crates/talyon-studies) · [docs](https://docs.rs/talyon-studies) | Chart studies, VPVR/FRVP, TPO profile, CVD, and Renko/Range bars |
| [`talyon-orderflow`](https://crates.io/crates/talyon-orderflow) · [docs](https://docs.rs/talyon-orderflow) | Multi-venue orderbook, heatmap, footprint bars, delta, and detectors |
| [`talyon-sizing`](https://crates.io/crates/talyon-sizing) · [docs](https://docs.rs/talyon-sizing) | Multi-asset position sizing, margin guard, split-entry and TP ladders |
| [`talyon-propguard`](https://crates.io/crates/talyon-propguard) · [docs](https://docs.rs/talyon-propguard) | Account & prop-firm drawdown, consistency, and news-blackout guardrails |
| [`talyon-alerts`](https://crates.io/crates/talyon-alerts) · [docs](https://docs.rs/talyon-alerts) | Price, trendline/ray cross, zone touch, and indicator alerts |
| [`talyon-orders`](https://crates.io/crates/talyon-orders) · [docs](https://docs.rs/talyon-orders) | OCO brackets, pending-order invalidation guards, and batch planners |
| [`talyon-positions`](https://crates.io/crates/talyon-positions) · [docs](https://docs.rs/talyon-positions) | Multi-stage partials, breakeven, 5-mode trailing stops, and safe reverse |
| [`talyon-copier`](https://crates.io/crates/talyon-copier) · [docs](https://docs.rs/talyon-copier) | Multi-account trade copier with per-follower risk scaling |
| [`talyon-analytics`](https://crates.io/crates/talyon-analytics) · [docs](https://docs.rs/talyon-analytics) | MAE/MFE excursion, session heatmaps, and zero-lookahead MTF replay |
| [`talyon-scanner`](https://crates.io/crates/talyon-scanner) · [docs](https://docs.rs/talyon-scanner) | Multi-symbol x multi-timeframe confluence screener |
| [`talyon-exec-audit`](https://crates.io/crates/talyon-exec-audit) · [docs](https://docs.rs/talyon-exec-audit) | Execution latency, signed slippage, and broker fill-quality telemetry |
| [`broker-wire`](https://crates.io/crates/broker-wire) · [docs](https://docs.rs/broker-wire) | Companion multi-broker wire-protocol SDK (MT5-compatible, FIX, cTrader Open API) |

## License

Licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](https://github.com/Jordan-Hall/talyon/blob/master/LICENSE).
