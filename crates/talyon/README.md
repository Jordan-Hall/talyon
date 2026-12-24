# talyon

[![crates.io](https://img.shields.io/crates/v/talyon.svg)](https://crates.io/crates/talyon)
[![docs.rs](https://img.shields.io/docsrs/talyon)](https://docs.rs/talyon)
[![License: MITNC-1.0](https://img.shields.io/badge/license-MITNC--1.0-blue.svg)](https://github.com/Jordan-Hall/talyon/blob/master/LICENSE)

Unified Rust multi-asset trading SDK covering Pine Script,
chart studies, orderflow microstructure, position sizing, prop-firm risk
guardrails, live position lifecycle, multi-account trade copying, analytics,
and companion broker wire protocols via [`broker-wire`](https://crates.io/crates/broker-wire).

## Install

```toml
[dependencies]
# Default: all deterministic trading crates + broker-wire (zero network I/O)
talyon = "0.1"

# Full stack: adds the talyon-core execution engine + all broker-wire transports
talyon = { version = "0.1", features = ["full"] }
```

## Part of the Talyon SDK family

| Crate | Feature | crates.io | docs.rs | Purpose |
|---|---|---|---|---|
| **`talyon`** (this crate) | — | [![crates.io](https://img.shields.io/crates/v/talyon.svg)](https://crates.io/crates/talyon) | [docs](https://docs.rs/talyon) | Unified umbrella SDK & `prelude` |
| `talyon-core` | `core` | [![crates.io](https://img.shields.io/crates/v/talyon-core.svg)](https://crates.io/crates/talyon-core) | [docs](https://docs.rs/talyon-core) | Multi-broker execution engine, risk ledger & HTTP/WS server |
| `talyon-pine` | `pine` | [![crates.io](https://img.shields.io/crates/v/talyon-pine.svg)](https://crates.io/crates/talyon-pine) | [docs](https://docs.rs/talyon-pine) | Pine Script v4/v5/v6 compiler, VM & 50+ TA library |
| `talyon-studies` | `studies` | [![crates.io](https://img.shields.io/crates/v/talyon-studies.svg)](https://crates.io/crates/talyon-studies) | [docs](https://docs.rs/talyon-studies) | Chart studies, VPVR/FRVP, TPO profile, CVD & Renko/Range |
| `talyon-orderflow` | `orderflow` | [![crates.io](https://img.shields.io/crates/v/talyon-orderflow.svg)](https://crates.io/crates/talyon-orderflow) | [docs](https://docs.rs/talyon-orderflow) | Multi-venue orderbook, heatmap, footprint & delta detectors |
| `talyon-sizing` | `sizing` | [![crates.io](https://img.shields.io/crates/v/talyon-sizing.svg)](https://crates.io/crates/talyon-sizing) | [docs](https://docs.rs/talyon-sizing) | Multi-asset position sizing, margin guard & split ladders |
| `talyon-propguard` | `propguard` | [![crates.io](https://img.shields.io/crates/v/talyon-propguard.svg)](https://crates.io/crates/talyon-propguard) | [docs](https://docs.rs/talyon-propguard) | Drawdown, consistency & news-blackout risk guardrails |
| `talyon-alerts` | `alerts` | [![crates.io](https://img.shields.io/crates/v/talyon-alerts.svg)](https://crates.io/crates/talyon-alerts) | [docs](https://docs.rs/talyon-alerts) | Price, trendline/ray cross, zone & indicator alerts |
| `talyon-orders` | `orders` | [![crates.io](https://img.shields.io/crates/v/talyon-orders.svg)](https://crates.io/crates/talyon-orders) | [docs](https://docs.rs/talyon-orders) | OCO brackets, pending guards & atomic batch planners |
| `talyon-positions` | `positions` | [![crates.io](https://img.shields.io/crates/v/talyon-positions.svg)](https://crates.io/crates/talyon-positions) | [docs](https://docs.rs/talyon-positions) | Multi-stage partials, breakeven, 5-mode trailing & safe reverse |
| `talyon-copier` | `copier` | [![crates.io](https://img.shields.io/crates/v/talyon-copier.svg)](https://crates.io/crates/talyon-copier) | [docs](https://docs.rs/talyon-copier) | Multi-account trade copier with per-follower risk scaling |
| `talyon-analytics` | `analytics` | [![crates.io](https://img.shields.io/crates/v/talyon-analytics.svg)](https://crates.io/crates/talyon-analytics) | [docs](https://docs.rs/talyon-analytics) | MAE/MFE excursion, heatmaps & zero-lookahead MTF replay |
| `talyon-scanner` | `scanner` | [![crates.io](https://img.shields.io/crates/v/talyon-scanner.svg)](https://crates.io/crates/talyon-scanner) | [docs](https://docs.rs/talyon-scanner) | Multi-symbol x multi-timeframe confluence screener |
| `talyon-exec-audit` | `exec-audit` | [![crates.io](https://img.shields.io/crates/v/talyon-exec-audit.svg)](https://crates.io/crates/talyon-exec-audit) | [docs](https://docs.rs/talyon-exec-audit) | Execution latency, signed slippage & fill-quality scorecards |
| `broker-wire` | `wire` | [![crates.io](https://img.shields.io/crates/v/broker-wire.svg)](https://crates.io/crates/broker-wire) | [docs](https://docs.rs/broker-wire) | Companion multi-broker wire-protocol SDK |

## License

Licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](https://github.com/Jordan-Hall/talyon/blob/master/LICENSE).
