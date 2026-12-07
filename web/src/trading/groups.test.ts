import { describe, expect, it } from "vitest";
import { HubError } from "../api/http";
import { stateDecoder } from "../api/trading";
import { groupResultWords, mergedTrades, mergeProblem, partialVolume, runGroup, type GroupAction } from "./groups";

const pos = (ticket: number, symbol = "XAUUSD", side = "buy", volume = 0.04) =>
  ({ ticket, symbol, side, volume, price_open: 4000, sl: 3990, tp: 4020 });
const state = (groups: number[][] = [[1, 2, 9]]) => stateDecoder({
  login: 5, server: "Demo", currency: "USD", balance: 1, equity: 1, timestamp_ms: 1,
  positions: [pos(1), pos(2), pos(3), pos(4, "XAUUSD", "sell"), pos(5, "BTCUSD")],
  orders: [{ ticket: 9, symbol: "XAUUSD", kind: "buy_limit", volume: 0.04, price: 3980, sl: 3970, tp: 4020 }],
  specs: { XAUUSD: { digits: 2, tick_size: 0.01, tick_value: 1, volume_min: 0.01, volume_step: 0.01, volume_max: 10, point: 0.01 } },
  quotes: {}, trade_groups: groups,
}, "$");
type Sent = { ticket: number; operation: { action: string } };
function fake(answer: (ticket: number) => { ok: boolean; error: string }) {
  const sent: Sent[] = [];
  const core = (_p: string, _d: unknown, _m: string, b: Sent) => {
    sent.push(b);
    return new Promise((done) => done(answer(b.ticket)));
  };
  return { sent, api: { core } as never };
}
const ok = () => ({ ok: true, error: "" });

describe("merged trades", () => {
  const actions: [GroupAction, number[]][] = [
    [{ action: "close" }, [1, 2, 9]],
    [{ action: "breakeven" }, [1, 2]],
    [{ action: "partial", percent: 50 }, [1, 2]],
    [{ action: "edit", sl: 3995, tp: null }, [1, 2, 9]],
  ];
  it.each(actions)("%o touches only the group, never the rest of the account", async (action, tickets) => {
    const f = fake(ok), s = state();
    await runGroup(f.api, s, mergedTrades(s)[0]!.trades, action);
    expect(f.sent.map((b) => b.ticket)).toEqual(tickets);
  });
  it("cancels an order and closes a position", async () => {
    const f = fake(ok), s = state();
    await runGroup(f.api, s, mergedTrades(s)[0]!.trades, { action: "close" });
    expect(f.sent.map((b) => b.operation.action)).toEqual(["close", "close", "cancel"]);
  });
  it("ignores closed tickets, other markets and the other side", () => {
    expect(mergedTrades(state([[1, 77]]))).toEqual([]);
    expect(mergedTrades(state([[1, 4, 5]]))).toEqual([]);
    expect(mergedTrades(state([[1, 4, 2]]))[0]!.trades.map((t) => t.ticket)).toEqual([1, 2]);
  });
  it("refuses a mix", () => {
    const [a, b, , sell, btc] = state().positions;
    expect(mergeProblem([a!, b!])).toBeNull();
    expect(mergeProblem([a!])).toMatch(/two/);
    expect(mergeProblem([a!, sell!])).toMatch(/buys or all sells/);
    expect(mergeProblem([a!, btc!])).toMatch(/one market/);
  });
  it("carries on past a refusal", async () => {
    const f = fake((t) => ({ ok: t !== 1, error: t === 1 ? "market closed" : "" })), s = state();
    const r = await runGroup(f.api, s, mergedTrades(s)[0]!.trades, { action: "close" });
    expect(r).toMatchObject({ done: 2, refused: ["#1: market closed"] });
    expect(groupResultWords(r, 3)).toMatch(/2 of 3/);
  });
  it("stops when the answer never came", async () => {
    const f = fake((t) => { if (t === 2) throw new TypeError("network"); return ok(); }), s = state();
    const r = await runGroup(f.api, s, mergedTrades(s)[0]!.trades, { action: "close" });
    expect(f.sent.map((b) => b.ticket)).toEqual([1, 2]);
    expect(r.unconfirmed).toBe(2);
  });
  it("counts an engine refusal as a refusal", async () => {
    const f = fake((t) => { if (t === 1) throw new HubError(400, "invalid"); return ok(); }), s = state();
    const r = await runGroup(f.api, s, mergedTrades(s)[0]!.trades, { action: "close" });
    expect(r.done).toBe(2);
  });
  it("splits lots on the broker's step, and never below its minimum", () => {
    expect(partialVolume(0.05, 50, 0.01, 0.01)).toBe(0.02);
    expect(partialVolume(0.01, 50, 0.01, 0.01)).toBeNull();
    expect(partialVolume(0.06, 50, 0.01, 0.01)).toBe(0.03);
  });
});
