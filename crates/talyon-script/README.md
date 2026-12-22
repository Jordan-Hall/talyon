# talyon-script

[![crates.io](https://img.shields.io/crates/v/talyon-script.svg)](https://crates.io/crates/talyon-script)
[![docs.rs](https://img.shields.io/docsrs/talyon-script)](https://docs.rs/talyon-script)
[![License: MITNC-1.0](https://img.shields.io/badge/license-MITNC--1.0-blue.svg)](https://github.com/Jordan-Hall/talyon/blob/master/LICENSE)

**TalyonScript** is a source-available, non-repainting, orderflow-native indicator and strategy scripting language built for traders and AI coding agents.

Unlike candle-only scripting languages or closed cloud runtimes:
- **Familiar TypeScript-like syntax** (`param`, `input`, `output`, `let`, `function onBar()`, `if/else`) that humans and LLMs write accurately on the first try.
- **Non-repainting by construction**: forward-only bar-by-bar VM with isolated per-callsite rolling state (`sma`, `ema`, `stdev`, `rsi`, `zscore`, `highest`, `lowest`, `crossover`, `crossunder`).
- **First-class Order Flow & Microstructure inputs**: `orderflow.buy_volume`, `orderflow.sell_volume`, `orderflow.delta`, `orderflow.cvd`, `orderflow.book_imbalance`, `orderflow.funding_rate`, `orderflow.open_interest`, `orderflow.liquidations_long`, `orderflow.liquidations_short`, `orderflow.poc`, `orderflow.spread`.
- **Direct execution signals**: emit `signal.buy()`, `signal.sell()`, and `signal.exit()` for `talyon-analytics` Research Gate backtesting and live `broker-wire` execution.
- **Portable everywhere**: pure Rust, zero unsafe code, zero OS dependencies — runs identically on Desktop, Android JNI, iOS FFI, `talyon-hub` MCP, and Browser WASM.

## Example (Aggregated CVD Bands + Orderflow Entry)

```ts
param("band_len", 60, { min: 10, max: 500 });
input("close", ohlcv.close);
input("buy", orderflow.buy_volume);
input("sell", orderflow.sell_volume);

output("cvd", line, lower);
output("upper", line, lower);
output("lower", line, lower);

let cvd = 0.0;

function onBar() {
  cvd = cvd + buy - sell;
  let sd = stdev(cvd, band_len);
  plot("cvd", cvd);
  plot("upper", cvd + sd);
  plot("lower", cvd - sd);
  if (cvd > cvd + sd * 0.5 && buy > sell * 1.5) {
    signal.buy();
  }
}
```
