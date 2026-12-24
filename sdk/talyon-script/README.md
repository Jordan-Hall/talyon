# TalyonScript SDK

Write custom **order-flow indicators and executable strategies** in clean TypeScript syntax, test them through Talyon's strict **60/20/20 Research Gate**, and run them natively on Desktop, Mobile, Browser WASM, or via **Talyon MCP** (`evaluate_script`).

## Why TalyonScript?

- TypeScript-like syntax, so editors and AI assistants already know it.
- Non-repainting by construction: a script only sees closed bars.
- Order-flow inputs alongside OHLCV.
- Strategies emit `signal.buy/sell/exit`, which go through the Research Gate before anything trades.
- Licensed under MIT + NO CLAUDE (MITNC-1.0); the same engine runs in Rust, WASM and the hub's MCP server.

## Editor & AI Autocomplete

Drop `/// <reference path="./index.d.ts" />` at the top of any `.talyon.ts` script in VS Code, Cursor, Claude Code, or Codex to get instant autocompletion for `ohlcv.*`, `orderflow.*`, `signal.*`, and all rolling TA functions.

## Examples

- [`examples/cvd_bands.talyon.ts`](examples/cvd_bands.talyon.ts) — Aggregated Cumulative Volume Delta with dynamic volatility bands
- [`examples/orderflow_absorption.talyon.ts`](examples/orderflow_absorption.talyon.ts) — Order-book imbalance + CVD absorption reversal strategy
