/// <reference types="node" />
import { readFileSync } from "node:fs";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { loadDeskRules, type DeskRules } from "../wasm/desk";
import { BrowserDesk } from "./browser-desk";
import type { Decoder } from "./decode";
import { HubError } from "./http";
import type { PaperAccount } from "./paper";
import { paperAsAccount, paperParts, PaperSession } from "./paper-desk";
import { accountMatches, stateDecoder } from "./trading";

const NOW = 1_766_400_000_000;
const any: Decoder<any> = (v) => v;
let rules: DeskRules;
beforeAll(async () => { rules = await loadDeskRules(readFileSync("src/wasm/generated/talyon_core/talyon_core_bg.wasm")); });
beforeEach(() => { vi.useFakeTimers({ now: NOW }); localStorage.clear(); });
afterEach(() => { vi.useRealTimers(); });

const quote = (bid: number, ask: number) => ({ symbol: "EURUSD", contract_size: 100_000, bid, ask, price: bid, spread: ask - bid, source: "live_broker_feed", note: "", updated_ms: NOW });
async function setUp(rulebook: unknown[] = []) {
  const paper: PaperAccount = {
    id: 7, name: "Practice", currency: "USD", starting_balance: 10_000, balance: 10_000, equity: 10_000, floating_pnl: 0, margin_used: 0, free_margin: 10_000, margin_level_pct: 0, peak_equity: 10_000,
    day_start_equity: 10_000, daily_dd_pct: 0, max_dd_pct: 0, profit_pct: 0, leverage: 100, daily_dd_limit_pct: 0, max_dd_limit_pct: 0, profit_target_pct: 0, status: "active", unpriced: 0,
    positions: [], orders: [], markets: [{ symbol: "EURUSD", digits: 5, contract_size: 100_000, per_unit: 100_000 }], recent_trades: [], created_ms: 1, updated_ms: 1,
  };
  const calls: unknown[][] = [];
  const reply = () => ({ accounts: [structuredClone(paper)] });
  let next = 1;
  const api = {
    list: async () => ({ ...reply(), symbols: [quote(1.1, 1.1002)] }),
    placeOrder: async (_a: number, b: any) => {
      calls.push(["place", b]);
      const t = { id: next++, account_id: 7, symbol: b.symbol, volume: b.volume, sl: b.sl ?? 0, tp: b.tp ?? 0, comment: b.comment };
      if (b.price) paper.orders.unshift({ ...t, kind: "buy_limit", price: b.price, created_ms: Date.now() });
      else paper.positions.unshift({ ...t, side: b.side, entry_price: 1.1002, mark_price: 1.1, floating_pnl: -2, margin_used: 110, opened_ms: Date.now() });
      return reply();
    },
    modifyOrder: async (...a: unknown[]) => { calls.push(["order", ...a]); return reply(); },
    cancelOrder: async (...a: unknown[]) => { calls.push(["cancel", ...a]); paper.orders = []; return reply(); },
    modifyPosition: async (...a: unknown[]) => { calls.push(["move", ...a]); throw new HubError(400, "For a buy, the stop goes below the price and the target above it."); },
    closePosition: async (...a: unknown[]) => { calls.push(["close", ...a]); paper.positions = []; return reply(); },
  };
  const session = await PaperSession.open(7, { api: api as never, ticks: () => () => undefined });
  const desk = new BrowserDesk({
    ...paperParts(session, { bars: async () => [] }), rules, armed: true, accountId: -7, storageKey: "paper",
    config: { read: async () => ({ version: 0, settings: {}, rulebook }), write: async () => undefined },
  });
  const state = () => desk.request("/core/state", stateDecoder, "GET");
  return { desk, paper, calls, state };
}
const change = (s: Awaited<ReturnType<Awaited<ReturnType<typeof setUp>>["state"]>>, ticket: number, expected: object, operation: object) => ({ mutation_id: `m-${ticket}-${JSON.stringify(operation)}`, account: { login: s.login, server: s.server, currency: s.currency }, ticket, expected, operation });

it("reads as an account like any other, ready to trade", async () => {
  const t = await setUp(), s = await t.state();
  expect(accountMatches(s, paperAsAccount(t.paper))).toBe(true);
  expect(s).toMatchObject({ balance: 10_000, currency: "USD", engine: { armed: true, transport_up: true } });
  expect(s.specs.EURUSD).toMatchObject({ digits: 5, tick_value: 1 });
});

it("buys with no stop, and closes a part of it", async () => {
  const t = await setUp();
  expect(await t.desk.request("/core/one-click", any, "POST", { client_mutation_id: "a", command: { type: "market", symbol: "EURUSD", side: "buy", volume: 0.3 } })).toMatchObject({ ok: true, price: 1.1002 });
  expect(t.calls[0]?.[1]).not.toHaveProperty("sl");
  const s = await t.state(), p = s.positions[0]!;
  await t.desk.request("/core/execution/trade-action", any, "POST", change(s, p.ticket, { symbol: p.symbol, direction: p.side, volume: p.volume, entry: p.price_open, sl: 0, tp: 0, stop_limit: 0, expiry: 0 }, { action: "close" }));
  expect(t.calls[1]).toMatchObject(["close", 7, 1, { close_pct: 100 }]);
  expect((await t.state()).positions).toHaveLength(0);
});

it("leaves a limit order waiting and cancels it by its own number", async () => {
  const t = await setUp();
  await t.desk.request("/core/one-click", any, "POST", { client_mutation_id: "b", command: { type: "pending", symbol: "EURUSD", kind: "buy_limit", volume: 0.1, price: 1.09 } });
  const s = await t.state(), o = s.orders[0]!;
  expect(o).toMatchObject({ ticket: 1_000_000_001, kind: "buy_limit", price: 1.09 });
  await t.desk.request("/core/execution/trade-action", any, "POST", change(s, o.ticket, { symbol: o.symbol, direction: o.kind, volume: o.volume, entry: o.price, sl: 0, tp: 0, stop_limit: 0, expiry: 0 }, { action: "cancel" }));
  expect(t.calls[1]).toEqual(["cancel", 7, 1]);
});

it("keeps to the trader's own rules", async () => {
  const t = await setUp([{ id: "stop", when: { event: "entry" }, limit: { metric: "has_stop", op: "is", value: 0 }, action: "refuse" }]);
  await expect(t.desk.request("/core/one-click", any, "POST", { client_mutation_id: "c", command: { type: "market", symbol: "EURUSD", side: "buy", volume: 0.1 } })).rejects.toMatchObject({ detail: expect.stringMatching(/no stop/) });
  expect(t.calls).toHaveLength(0);
});

it("lists closed trades as deals the history can pair up", async () => {
  const t = await setUp();
  t.paper.recent_trades.push({ id: 3, account_id: 7, symbol: "EURUSD", side: "buy", volume: 0.1, entry_price: 1.1, exit_price: 1.2, sl: 0, tp: 0, pnl: 1000, r_multiple: 0, reason: "", opened_ms: NOW - 60_000, closed_ms: NOW - 30_000 });
  await vi.advanceTimersByTimeAsync(4_500);
  const deals = (await t.desk.request("/core/deals", any, "GET")) as any[];
  expect(deals.map((d) => [d.entry, d.side, d.profit])).toEqual(expect.arrayContaining([["in", "buy", 0], ["out", "sell", 1000]]));
  expect(new Set(deals.map((d) => d.position_id)).size).toBe(1);
});

it("asks again under the same number when the answer to an order is lost, and never after a no", async () => {
  const t = await setUp(), sent: string[] = [];
  const api = (session: any) => session.o.api;
  const session = await PaperSession.open(7, { api: { list: async () => ({ accounts: [structuredClone(t.paper)], symbols: [quote(1.1, 1.1002)] }), placeOrder: async (_: number, b: any) => {
    sent.push(b.client_mutation_id);
    if (sent.length === 1) throw new TypeError("Failed to fetch");
    return { accounts: [structuredClone(t.paper)] };
  } } as never, ticks: () => () => undefined });
  const done = session.sendTrade({ type: "market", symbol: "EURUSD", side: "buy", volume: 0.1 });
  await vi.advanceTimersByTimeAsync(700);
  expect((await done).status).toBe(10009);
  expect(sent).toHaveLength(2);
  expect(sent[0]).toMatch(/^[\w-]{8,80}$/);
  expect(sent[1]).toBe(sent[0]);
  api(session).placeOrder = async (_: number, b: any) => { sent.push(b.client_mutation_id); throw new HubError(400, "Not enough free margin."); };
  await expect(session.sendTrade({ type: "market", symbol: "EURUSD", side: "buy", volume: 0.1 })).rejects.toThrow();
  expect(sent).toHaveLength(3);
  expect(sent[2]).not.toBe(sent[0]);
});
