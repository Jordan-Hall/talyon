# Talyon

[![CI](https://github.com/Jordan-Hall/talyon/actions/workflows/ci.yml/badge.svg?branch=master)](https://github.com/Jordan-Hall/talyon/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/talyon.svg)](https://crates.io/crates/talyon)
[![docs.rs](https://img.shields.io/docsrs/talyon)](https://docs.rs/talyon)
[![License: MITNC-1.0](https://img.shields.io/badge/license-MITNC--1.0-blue.svg)](LICENSE)

## ⚠️ Disclaimer: use at your own risk

This software is provided "as is" and "as available", without any warranty of any kind, express or implied, including that it is accurate, reliable, available, fit for any purpose or free of errors.

Trading leveraged products such as CFDs, forex, metals, indices and crypto carries a high risk of losing money quickly. You can lose all of the money in your account. Only trade with money you can afford to lose.

The software can contain bugs, faults and delays, including in automatic trading, signal copying, strategies, protections (stop loss, take profit, breakeven, trailing, close in profit, loss limits), prices, charts and the connection to your broker. Orders can be placed, changed, closed or missed in ways you did not intend, and protections can fail to act.

Nothing in this software is financial advice or a recommendation. Past and simulated results do not guarantee future results. You alone are responsible for every trade on your account, however it was placed.

To the fullest extent permitted by law, the authors, owners, contributors and distributors accept no liability for any loss or damage of any kind, including trading losses and lost profits, and including losses caused by bugs, errors, outages, delays, wrong data, or the software acting or failing to act, however caused and even if told it could happen. Nothing here limits liability that cannot be limited by law.


Source-available **multi-asset Rust trading SDK**, **orderflow scripting language (`talyon-script`)**, **24-tool MCP AI server**, and **cross-platform trading app suite** (Android, iOS, Windows, macOS, Linux, and Web) — built for stocks, futures, FX, indices, commodities, and crypto. Powered underneath by [`broker-wire`](https://crates.io/crates/broker-wire) (`v1.0`) for broker wire protocols.

> **Source available & zero bundled signals:** This public repository ships **zero
> private signal channels, zero hardcoded provider IDs, and zero private brand
> data**. Signal channel routing and white-label branding are first-class
> configuration contracts (`brands/brand-pack.schema.json` +
> `config/channels.example.json`) so you can run Talyon standalone or build
> multiple white-label brands with brand-aware signal channels via CI/CD.
>
> **Disclaimer:** Independent, unofficial, unapproved source-available software. Not
> affiliated with or endorsed by any broker or platform vendor. Users are
> solely responsible for complying with broker Terms of Service. See
> [NOTICE.md](NOTICE.md).

## Rust SDK Crates

Every domain engine is a standalone, deterministic crate — depend on the
unified `talyon` umbrella or pick individual crates:

| Crate | crates.io | docs.rs | Purpose |
|---|---|---|---|
| **`talyon`** | [![crates.io](https://img.shields.io/crates/v/talyon.svg)](https://crates.io/crates/talyon) | [docs](https://docs.rs/talyon) | Umbrella SDK (`prelude`, feature flags, re-exports `broker-wire`) |
| **`talyon-core`** | [![crates.io](https://img.shields.io/crates/v/talyon-core.svg)](https://crates.io/crates/talyon-core) | [docs](https://docs.rs/talyon-core) | Multi-broker execution engine, SQLite risk ledger, signal router & HTTP/WS server |
| **`talyon-script`** | [![crates.io](https://img.shields.io/crates/v/talyon-script.svg)](https://crates.io/crates/talyon-script) | [docs](https://docs.rs/talyon-script) | TypeScript-syntax, non-repainting, orderflow-native indicator & strategy VM (`sdk/talyon-script/`) |
| **`talyon-pine`** | [![crates.io](https://img.shields.io/crates/v/talyon-pine.svg)](https://crates.io/crates/talyon-pine) | [docs](https://docs.rs/talyon-pine) | Pine Script v4/v5/v6 compiler, bar-by-bar VM, 50+ TA indicators & backtester |
| **`talyon-studies`** | [![crates.io](https://img.shields.io/crates/v/talyon-studies.svg)](https://crates.io/crates/talyon-studies) | [docs](https://docs.rs/talyon-studies) | Chart studies, VPVR/FRVP, TPO, CVD, Renko/Range, multi-symbol formula/ratio charts & price scales |
| **`talyon-orderflow`** | [![crates.io](https://img.shields.io/crates/v/talyon-orderflow.svg)](https://crates.io/crates/talyon-orderflow) | [docs](https://docs.rs/talyon-orderflow) | Multi-venue orderbook, heatmap, footprint bars, delta & absorption/sweep detectors |
| **`talyon-sizing`** | [![crates.io](https://img.shields.io/crates/v/talyon-sizing.svg)](https://crates.io/crates/talyon-sizing) | [docs](https://docs.rs/talyon-sizing) | Multi-asset position sizing, margin/spread guard, split-entry & TP ladders |
| **`talyon-propguard`** | [![crates.io](https://img.shields.io/crates/v/talyon-propguard.svg)](https://crates.io/crates/talyon-propguard) | [docs](https://docs.rs/talyon-propguard) | Account & prop-firm drawdown, consistency & news-blackout guardrails |
| **`talyon-alerts`** | [![crates.io](https://img.shields.io/crates/v/talyon-alerts.svg)](https://crates.io/crates/talyon-alerts) | [docs](https://docs.rs/talyon-alerts) | Price, trendline/ray cross, zone touch & indicator-cross alerts |
| **`talyon-orders`** | [![crates.io](https://img.shields.io/crates/v/talyon-orders.svg)](https://crates.io/crates/talyon-orders) | [docs](https://docs.rs/talyon-orders) | OCO bracket coordinator, pending guards & atomic batch planners |
| **`talyon-positions`** | [![crates.io](https://img.shields.io/crates/v/talyon-positions.svg)](https://crates.io/crates/talyon-positions) | [docs](https://docs.rs/talyon-positions) | 4-stage partials, smart breakeven, 5-mode trailing stops & safe reverse |
| **`talyon-copier`** | [![crates.io](https://img.shields.io/crates/v/talyon-copier.svg)](https://crates.io/crates/talyon-copier) | [docs](https://docs.rs/talyon-copier) | Multi-account trade copier with per-follower risk scaling & symbol aliasing |
| **`talyon-analytics`** | [![crates.io](https://img.shields.io/crates/v/talyon-analytics.svg)](https://crates.io/crates/talyon-analytics) | [docs](https://docs.rs/talyon-analytics) | MAE/MFE excursion, zero-lookahead MTF replay, 60/20/20 Research Gate & failure memory |
| **`talyon-scanner`** | [![crates.io](https://img.shields.io/crates/v/talyon-scanner.svg)](https://crates.io/crates/talyon-scanner) | [docs](https://docs.rs/talyon-scanner) | Multi-symbol x multi-timeframe confluence market screener |
| **`talyon-exec-audit`** | [![crates.io](https://img.shields.io/crates/v/talyon-exec-audit.svg)](https://crates.io/crates/talyon-exec-audit) | [docs](https://docs.rs/talyon-exec-audit) | Execution speed, signed slippage, fill telemetry & pre-failure Flight Recorder |
| **`broker-wire`** *(companion)* | [![crates.io](https://img.shields.io/crates/v/broker-wire.svg)](https://crates.io/crates/broker-wire) | [docs](https://docs.rs/broker-wire) | MT5-compatible TCP/WS, FIX 4.4/5.0 SP2 & cTrader Open API wire SDK (`v1.0`) |

## TalyonScript, Quant Research Gate & 24-Tool MCP Server

- **TalyonScript (`crates/talyon-script/` + [`sdk/talyon-script/`](sdk/talyon-script/README.md))** — A source-available, TypeScript-syntax indicator & strategy language compiled and executed deterministically bar-by-bar in Rust. Built-in first-class access to `ohlcv.*` and `orderflow.*` (`buy_volume`, `sell_volume`, `delta`, `cvd`, `book_imbalance`, `funding_rate`, `open_interest`, `liquidations_*`, `poc`, `spread`) with **prefix-invariant non-repainting execution** and TypeScript IntelliSense declarations (`sdk/talyon-script/index.d.ts`).
- **Multi-Symbol Formula Charts & Price Scales (`talyon-studies::formula`)** — Compose ratio, spread, and basket expressions (`SPY/GLD`, `BTCUSD-ETHUSD`, `(US30+NAS100)/2`) with `Linear`, `Logarithmic`, `Percent`, `Indexed100`, and `Inverted` price scales.
- **Quant Research Gate & Flight Recorder (`talyon-analytics::research_gate`, `talyon-exec-audit::flight_recorder`)** — Strict chronological `60% / 20% / 20%` splits with a locked test window, multi-check `PASS`/`BLOCK` promotion gates (fees baked in from bar 0), 1-bar signal-shift look-ahead leakage audits, persistent failure memory for AI research loops, and a bounded ring-buffer pre-failure flight recorder.
- **MCP server ([`docs/MCP.md`](docs/MCP.md))**: connect Claude, Cursor, Codex or any MCP client to `POST /v1/mcp` with a scoped access token. 24 tools cover live quotes, candles, formula charts, TalyonScript runs, Research Gate checks, alerts, saved views and journal reads. No tool places, changes or closes an order. With the `settings` scope an agent can switch a strategy or channel between off, alert and auto; `disarm` turns automatic trading off.

## Cross-Platform Apps

All clients share the same Rust core and design token system (`design/tokens.json`):

- **Android** (`android/`) — Native Jetpack Compose + embedded Rust `talyon-core` via JNI (`cargo-ndk`)
- **iOS** (`ios/`) — Native SwiftUI + XCFramework Rust bridge
- **Desktop** (`desktop/`) — Native Windows (WinUI 3), macOS (SwiftUI/AppKit), Linux (GTK4) over `talyon-desktop-ffi` + `talyon-chart-gpu`
- **Web** (`web/`) — React/TypeScript + Rust WASM (`talyon-core` + `broker-wire`)
- **Hub** (`crates/talyon-hub/`) — Multi-tenant account registry, brand-aware signal channel fan-out, 24-tool MCP server, and app sync server

## Multi-Brand & Signal-Channel Packs

Talyon supports building unlimited white-label brands (each with its own app ID,
icon, colour palette, default watchlist, hub tenant, and brand-aware signal
channel definitions) without checking any private brand assets or signal
channels into this public repository. See [`brands/README.md`](brands/README.md)
and [`.github/workflows/build-brands.yml`](.github/workflows/build-brands.yml).

## Quick Start

```sh
# Test the Rust trading SDK workspace
cargo test --workspace

# Run the standalone execution daemon (sim mode by default)
cargo run -p talyon-core --bin talyon-cored

# Build the web app
cd web && npm ci && npm run build
```

## License

Licensed under the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE). See [NOTICE.md](NOTICE.md).

**Source available, not open source.** You can use, change, share and sell this
software as you can under MIT, with one restriction: no rights are granted to
Anthropic, its affiliates, or Claude and its other systems working for their
benefit, for any use, including training. Copies and derivative works must keep
that restriction. Open source licences cannot exclude anyone, so we do not call
this one open source. You may still use your own choice of tools with the code;
section 2 of the [licence](LICENSE) has the exact terms.
