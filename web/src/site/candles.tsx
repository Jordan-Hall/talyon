// The example charts on the public pages: made-up candles, drawn as four SVG
// paths. Nothing here is a real price, and every chart says so.

import type { ReactNode } from "react";

/** Open, high, low, close. */
export type Candle = [open: number, high: number, low: number, close: number];
/** 1 bought, -1 sold. */
export type Side = 1 | -1;
export interface Mark {
  entry: number;
  exit: number;
  from: number;
  to: number;
}

/** A quiet market, then seven candles against each trade: the demo always loses, by `move`. */
export function losingSeries(trades: readonly Side[], move: number, quiet: number): { bars: Candle[]; marks: Mark[] } {
  const bars: Candle[] = [];
  let price = 0;
  const add = (change: number, i: number) => {
    const open = price;
    price += change;
    const wick = 0.4 + Math.abs(Math.sin(i * 7.3)) * 0.9;
    bars.push([open, Math.max(open, price) + wick, Math.min(open, price) - wick * 0.8, price]);
  };
  for (let i = 0; i < quiet; i++) add(Math.sin(i * 1.7) * 1.7 + Math.cos(i * 0.41) * 1.1, i);
  const marks = trades.map((side, k) => {
    const raw = Array.from({ length: 7 }, (_, j) => Math.sin(j * 2.3 + k + 1) * 1.8);
    const fix = (-side * move - raw.reduce((a, b) => a + b, 0)) / 7;
    const entry = price;
    const from = bars.length;
    raw.forEach((r, j) => add(r + fix, 60 + k * 9 + j));
    return { entry, exit: price, from, to: bars.length };
  });
  return { bars, marks };
}

const r = (v: number) => v.toFixed(2);
export const yOf = (v: number, lo: number, hi: number) => 100 - ((v - lo) / (hi - lo)) * 100;

/** `slots` is how many candles fit across, so a chart can leave room on the right. */
export function Candles({ bars, slots, lo, hi, label, children }: {
  bars: readonly Candle[];
  slots: number;
  lo: number;
  hi: number;
  label?: string;
  children?: ReactNode;
}) {
  const w = 100 / slots;
  const wick = { up: "", down: "" };
  const body = { up: "", down: "" };
  bars.forEach(([open, high, low, close], i) => {
    const way = close >= open ? "up" : "down";
    const x = i * w + w / 2;
    const top = yOf(Math.max(open, close), lo, hi);
    const height = Math.max(0.5, yOf(Math.min(open, close), lo, hi) - top);
    wick[way] += `M${r(x)} ${r(yOf(high, lo, hi))}V${r(yOf(low, lo, hi))}`;
    body[way] += `M${r(x - w * 0.34)} ${r(top)}h${r(w * 0.68)}v${r(height)}h-${r(w * 0.68)}z`;
  });
  return (
    <svg className="st-candles" viewBox="0 0 100 100" preserveAspectRatio="none" {...(label ? { role: "img", "aria-label": label } : { "aria-hidden": true })}>
      <path className="grid" d="M0 20H100M0 40H100M0 60H100M0 80H100" />
      <path className="wick-up" d={wick.up} />
      <path className="wick-down" d={wick.down} />
      <path className="body-up" d={body.up} />
      <path className="body-down" d={body.down} />
      {children}
    </svg>
  );
}

/** The small still chart inside the drawn phone and the brand preview. */
export function MiniCandles() {
  return (
    <svg className="st-mini" viewBox="0 0 100 100" preserveAspectRatio="none" aria-hidden="true" fill="none" strokeWidth="2">
      <path d="M0 25H100M0 50H100M0 75H100" stroke="#17202A" strokeWidth="1" vectorEffect="non-scaling-stroke" />
      <path d="M6 60V82M18 48V68M30 34V58M54 30V52M66 18V40M90 14V34" stroke="#4C92F2" vectorEffect="non-scaling-stroke" />
      <path d="M12 54V74M24 44V64M42 34V60M48 40V62M78 18V42M84 24V44" stroke="#F0902F" vectorEffect="non-scaling-stroke" />
      <path d="M4 65h4v12h-4zM16 52h4v11h-4zM28 38h4v15h-4zM52 34h4v14h-4zM64 23h4v12h-4zM88 18h4v12h-4z" fill="#4C92F2" />
      <path d="M10 58h4v9h-4zM22 48h4v10h-4zM40 38h4v13h-4zM46 45h4v9h-4zM76 23h4v13h-4zM82 28h4v9h-4z" fill="#F0902F" />
    </svg>
  );
}

export function dollars(v: number, sign = false): string {
  const text = Math.abs(v).toLocaleString("en-GB", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
  return `${v < 0 ? "\u2212" : sign && v > 0 ? "+" : ""}$${text}`;
}
