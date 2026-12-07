/**
 * TalyonScript SDK Type Definitions (v0.1)
 *
 * Non-repainting, orderflow-native indicator and strategy scripting language
 * executed deterministically by `talyon-script` across Desktop, Mobile, Hub MCP,
 * and Browser WASM.
 */

declare type f64 = number;
declare type i32 = number;

declare interface ParamOptions {
  min?: number;
  max?: number;
  step?: number;
  description?: string;
}

declare interface InputOptions {
  side?: "BUY" | "SELL";
  missing?: "zero" | "nan";
  description?: string;
}

declare interface OutputOptions {
  width?: number;
  color?: string;
  opacity?: number;
  description?: string;
}

declare const line: "line";
declare const histogram: "histogram";
declare const area: "area";
declare const dots: "dots";
declare const overlay: "overlay";
declare const lower: "lower";

/** Built-in OHLCV candle fields for the current bar. */
declare const ohlcv: {
  readonly open: f64;
  readonly high: f64;
  readonly low: f64;
  readonly close: f64;
  readonly volume: f64;
  readonly time: f64;
};

/** Built-in real-time order-flow & microstructure fields for the current bar. */
declare const orderflow: {
  readonly buy_volume: f64;
  readonly sell_volume: f64;
  readonly delta: f64;
  readonly cvd: f64;
  readonly book_bid_vol: f64;
  readonly book_ask_vol: f64;
  readonly book_imbalance: f64;
  readonly funding_rate: f64;
  readonly open_interest: f64;
  readonly liquidations_long: f64;
  readonly liquidations_short: f64;
  readonly poc: f64;
  readonly spread: f64;
};

declare const open: f64;
declare const high: f64;
declare const low: f64;
declare const close: f64;
declare const volume: f64;
declare const bar_index: i32;

/** Declare a configurable numeric parameter. */
declare function param(name: string, defaultValue: f64, options?: ParamOptions): void;
/** Bind an input stream (`ohlcv.*` or `orderflow.*`) to a local variable alias. */
declare function input(alias: string, source: f64, options?: InputOptions): void;
/** Declare a named plot output stream (`overlay` or `lower` pane). */
declare function output(
  name: string,
  style?: "line" | "histogram" | "area" | "dots",
  pane?: "overlay" | "lower",
  options?: OutputOptions
): void;

/** Emit a value for a named output stream on the current bar. */
declare function plot(name: string, value: f64): f64;

/** Discrete trade signals (validated by `talyon-analytics` Research Gate & executed by `broker-wire`). */
declare const signal: {
  buy(): boolean;
  sell(): boolean;
  exit(): boolean;
};

/** Stateful rolling technical indicators (isolated per callsite, zero repainting). */
declare function sma(value: f64, length: i32): f64;
declare function ema(value: f64, length: i32): f64;
declare function stdev(value: f64, length: i32): f64;
declare function zscore(value: f64, length: i32): f64;
declare function rsi(value: f64, length: i32): f64;
declare function highest(value: f64, length: i32): f64;
declare function lowest(value: f64, length: i32): f64;
declare function crossover(a: f64, b: f64): boolean;
declare function crossunder(a: f64, b: f64): boolean;

/** Pure math helpers. */
declare function abs(x: f64): f64;
declare function sqrt(x: f64): f64;
declare function min(a: f64, b: f64): f64;
declare function max(a: f64, b: f64): f64;
declare function clamp(x: f64, lo: f64, hi: f64): f64;
declare function nz(x: f64, replacement?: f64): f64;
declare function isNaN(x: f64): boolean;
