import { expect, it } from "vitest";
import { readDrawings, readLive } from "./liveChart";
import { applyToChart, chartContext, readSuggestion } from "./suggestions";

const symbols = ["XAUUSD.r", "BTCUSD"];
const order = (side: string, entry: number, stop: number, target?: number) => readSuggestion("propose_order", { symbol: "XAUUSD", side, entry, stop, target }, symbols);

it("takes an order only with its stop and target on the right sides", () => {
  expect(order("buy", 10, 9, 12)).toMatchObject({ symbol: "XAUUSD.r", buy: true });
  expect(order("sell", 10, 11, 8)).toMatchObject({ buy: false });
  expect(order("buy", 10, 11, 12)).toBeNull();
  expect(order("buy", 10, 9)).toBeNull();
  expect(order("hold", 10, 9, 12)).toBeNull();
});

it("offers nothing this chart cannot do", () => {
  for (const [n, a] of [
    ["propose_study", { study: "magic" }],
    ["propose_study", { study: "constructor" }],
    ["propose_chart", { symbol: "NVDA", timeframe: "H1" }],
    ["propose_chart", { symbol: "BTCUSD", timeframe: "H3" }],
    ["propose_drawing", { symbol: "BTCUSD", kind: "trend", price: 1, price2: 2, time: 5, time2: 5 }],
    ["close_trade", { symbol: "BTCUSD", ticket: 1 }],
    ["propose_alert", null],
  ] as const) expect(readSuggestion(n, a, symbols)).toBeNull();
});

it("draws an order as a plan and keeps what was there", () => {
  const s = order("buy", 10, 9, 12)!;
  const once = applyToChart({ other: 1 }, s, "a", "#fff", 100)!;
  const twice = applyToChart(once, readSuggestion("propose_drawing", { symbol: "XAUUSD.r", kind: "level", price: 11, label: "High" }, symbols)!, "b", "#fff", 100)!;
  expect(twice.other).toBe(1);
  expect(readDrawings(twice, "XAUUSD").map((d) => [d.tool, d.points.map((p) => p.price)])).toEqual([["long_position", [10, 9, 12]], ["hline", [11]]]);
});

it("adds a study, and says what is showing", () => {
  const e = applyToChart({}, readSuggestion("propose_study", { study: "RSI 14" }, symbols)!, "a", "#fff", 1)!;
  expect(readLive(e).oscPane).toBe("rsi");
  const c = chartContext("BTCUSD", "H1", [{ time: 1, open: 1, high: 2, low: 0.5, close: 1.5 }], e);
  expect(c.indicators_showing).toContain("rsi");
  expect(c.candles).toEqual([[1, 1, 2, 0.5, 1.5, 0]]);
});
