import { beforeEach, expect, test } from "vitest";

import { AnonPaperStore, liveQuote, moneyPerUnit } from "./anonPaper";
import type { PaperSymbolQuote } from "./paper";

const q = (symbol: string, bid: number, ask: number, contract_size: number, updated_ms = Date.now()): PaperSymbolQuote => ({
  symbol, contract_size, price: (bid + ask) / 2, bid, ask, spread: ask - bid, source: "test", note: "", updated_ms,
});
const gold = (bid: number) => q("XAUUSD", bid, bid + 0.3, 100);
const order = { symbol: "XAUUSD", side: "buy" as const, risk_pct: 0.5, sl: 2490, tp: 2520 };
const id = () => AnonPaperStore.list([])[0]!.id;

beforeEach(() => localStorage.clear());

test("nothing is priced without a recent quote of its own", () => {
  expect(liveQuote("XAUUSD", [])).toBeUndefined();
  expect(liveQuote("XAUUSD", [q("XAUUSD", 2500, 2500.3, 100, Date.now() - 6 * 60_000)])).toBeUndefined();
  expect(liveQuote("XAUUSD", [q("XAUUSD", 0, 0, 100)])).toBeUndefined();
  expect(moneyPerUnit("US30", "USD", [gold(2500)])).toBeNull();
  expect(moneyPerUnit("GBPJPY", "USD", [q("GBPJPY", 190, 190.1, 100000)])).toBeNull();
  expect(moneyPerUnit("USDJPY", "USD", [q("USDJPY", 150, 150, 100000)])).toBeCloseTo(100000 / 150);
});

test("an order is refused with no live price", () => {
  expect(() => AnonPaperStore.placeOrder(id(), order, [])).toThrow(/no live price/);
});

test("a stop fills at the price there is, a target at its own", () => {
  AnonPaperStore.placeOrder(id(), order, [gold(2500)]);
  const [a] = AnonPaperStore.tick([gold(2480)]).accounts;
  expect(a!.positions).toHaveLength(0);
  expect(a!.recent_trades[0]!.exit_price).toBe(2480);
  AnonPaperStore.placeOrder(id(), order, [gold(2500)]);
  const [b] = AnonPaperStore.tick([gold(2530)]).accounts;
  expect(b!.recent_trades[0]!.exit_price).toBe(2520);
});

test("a stop and target are never demanded, and breakeven never closes a losing trade", () => {
  const [open] = AnonPaperStore.placeOrder(id(), { symbol: "XAUUSD", side: "buy", volume: 0.1 }, [gold(2500)]);
  expect(open!.positions[0]).toMatchObject({ volume: 0.1, sl: 0, tp: 0 });
  const pos = open!.positions[0]!.id;
  expect(() => AnonPaperStore.moveToBreakeven(id(), pos, [gold(2499)])).toThrow(/not in profit/);
  expect(AnonPaperStore.moveToBreakeven(id(), pos, [gold(2510)])[0]!.positions[0]!.sl).toBeCloseTo(2500.3);
  expect(() => AnonPaperStore.placeOrder(id(), { symbol: "XAUUSD", side: "buy", risk_pct: 1 }, [gold(2500)])).toThrow(/needs a stop/);
});

test("a position with no price has no profit and judges no limit", () => {
  AnonPaperStore.placeOrder(id(), order, [gold(2500)]);
  const [a] = AnonPaperStore.tick([]).accounts;
  expect(a!.unpriced).toBe(1);
  expect(a!.positions[0]!.floating_pnl).toBeNull();
  expect(a!.equity).toBe(a!.balance);
  expect(() => AnonPaperStore.closePosition(id(), a!.positions[0]!.id, 100, "Manual close", [])).toThrow(/no live price/);
});
