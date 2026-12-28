/// <reference types="node" />
import { readFileSync } from "node:fs";
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { loadDeskRules, type DeskRules } from "../wasm/desk";
import { BrowserDesk, type DeskConfigStore, type DeskSession } from "./browser-desk";
import { HubError, Problem } from "./http";
import type { Decoder } from "./decode";
import type { NativeTradeCommand, NativeTradeResult } from "./native-session";

const NOW = 1_766_400_000_000;
const any: Decoder<any> = (v) => v;
let rules: DeskRules;
beforeAll(async () => { rules = await loadDeskRules(readFileSync("src/wasm/generated/talyon_core/talyon_core_bg.wasm")); });
beforeEach(() => { vi.useFakeTimers({ now: NOW }); localStorage.clear(); });
afterEach(() => { vi.useRealTimers(); });

const spec = { symbol: "XAUUSD", digits: 2, point: 0.01, tick_size: 0.01, tick_value: 1, volume_min: 0.01, volume_step: 0.01, volume_max: 100, contract_size: 100, stops_level_points: 0, freeze_level_points: 0 };
const position = (extra: object = {}) => ({ ticket: 7, symbol: "XAUUSD", side: "buy", volume: 0.1, price_open: 2600, sl: 2590, tp: 0, profit: 0, swap: 0, commission: 0, time_open: 0, comment: "", magic: 0, ...extra });
const placed = (extra: Partial<NativeTradeResult> = {}): NativeTradeResult => ({ request_id: 1, status: 10009, order: "70", deal: "71", volume_units: "10000000", price: 2600.2, ...extra }) as NativeTradeResult;

function setUp(o: { rulebook?: unknown[]; settings?: Record<string, unknown>; mode?: string; read_only?: boolean; armed?: boolean; paper?: boolean; deals?: object[]; config?: Partial<DeskConfigStore> } = {}) {
  const account = { positions: [] as object[], orders: [] as object[], connected: true, balance: 10_000, readable: true };
  const sent: NativeTradeCommand[] = [];
  let reply: (command: NativeTradeCommand) => NativeTradeResult | Promise<NativeTradeResult> = () => placed();
  let late: ((row: NativeTradeResult) => void) | undefined;
  let heard: (frame: any) => unknown = () => undefined;
  const session = {
    get connected() { return account.connected; },
    account: { login: "1", server: "Demo", mode: o.mode ?? "demo", read_only: o.read_only ?? false },
    deskSnapshot: () => JSON.stringify({
      login: 1, server: "Demo", currency: "USD", balance: account.balance, equity: account.balance + account.positions.reduce((sum: number, p: any) => sum + (p.profit ?? 0), 0), margin: 0, margin_free: account.balance, margin_level: 0,
      positions: account.positions, orders: account.orders, specs: { XAUUSD: spec }, timestamp_ms: Date.now(), server_utc_offset_seconds: 0,
      quotes: { XAUUSD: { symbol: "XAUUSD", time_ms: Date.now(), bid: 2600, ask: 2600.2 } },
    }),
    deskTicks: () => "[]", followIds: () => [1], follow: async () => undefined,
    subscribe: (f: typeof heard) => { heard = f; return () => undefined; },
    read: async () => { if (!account.readable) throw new Problem("No answer."); return { command: 101, body: new Uint8Array() }; },
    sendTrade: async (command: NativeTradeCommand, _b: number, _a: number, _s: unknown, l: typeof late) => { sent.push(command); late = l; return reply(command); },
    close: vi.fn(async () => undefined),
  } as unknown as DeskSession;
  const saved = { version: 3, settings: o.settings ?? {}, rulebook: o.rulebook ?? [] };
  const config: DeskConfigStore = {
    read: async () => structuredClone(saved),
    write: async (base, settings, rulebook) => {
      if (base !== saved.version) throw new HubError(409, "version_conflict");
      Object.assign(saved, { version: base + 1, settings, rulebook });
    },
    ...o.config,
  };
  const make = (armed = o.armed ?? true) => new BrowserDesk({
    session, rules, config, armed, paper: o.paper ?? false, accountId: 5, storageKey: "desk",
    codec: { barRequest: () => new Uint8Array(), bars: () => ({ oldest: null, bars: [] }), dealRequest: () => new Uint8Array(), deals: () => JSON.stringify({ deals: o.deals ?? [] }) },
  });
  return { desk: make(), make, session, account, sent, saved, answer: (f: typeof reply) => { reply = f; }, late: (row: NativeTradeResult) => late?.(row), hear: (command: number) => heard({ command }) };
}
const buy = (extra: object = {}) => ({ client_mutation_id: "web-1", command: { type: "market", symbol: "XAUUSD", side: "buy", volume: 0.1, ...extra } });
const refusal = async (p: Promise<unknown>) => { const e = await p.then(() => null, (e: unknown) => e); expect(e).toBeInstanceOf(HubError); return e as HubError; };

describe("where the day started", () => {
  const today = Math.floor(NOW / 86_400_000) * 86_400;
  const rule = (value: number) => [{ id: "day", when: { event: "entry" }, limit: { metric: "day_pnl_pct", op: "min", value }, action: "refuse" }];
  const row = (ticket: number, kind: number, entry: number, profit: number, at: number, extra: object = {}) => ({ ticket, order: ticket, position: 1, symbol: kind > 1 ? "" : "XAUUSD", kind, entry, volume_units: 10_000_000, price: 2600, profit, swap: 0, commission: 0, server_seconds: at, comment: "", ...extra });
  const status = async (t: ReturnType<typeof setUp>) => JSON.stringify(await t.desk.request("/core/rulebook/status", any, "POST", { symbol: "XAUUSD", side: "buy", lots: 0.1, sl: 2590 }));

  it("does not take a deposit for profit, however often it is looked at", async () => {
    // 400 lost of 10,000, then 1,000 paid in: 4% down before it, and after.
    const deals = [row(1, 0, 0, 0, today + 10), row(2, 1, 1, -400, today + 20), row(3, 2, 0, 1_000, today + 30)];
    const t = setUp({ rulebook: rule(-3), deals });
    t.account.balance = 10_600;
    for (let i = 0; i < 2; i++) expect((await refusal(t.desk.request("/core/one-click", any, "POST", buy()))).detail).toMatch(/the day is down 4\.0%/);
    expect(t.sent).toHaveLength(0);
  });

  it("moves the peak with money paid in and out while the page was open or closed", async () => {
    const deals: object[] = [row(1, 2, 0, 10_000, today - 90_000)];
    const t = setUp({ rulebook: rule(-50), deals });
    await status(t);
    const peak = () => JSON.parse(localStorage.getItem("desk")!).peak;
    expect(peak()).toBe(10_000);
    for (const [ticket, amount, open] of [[2, 5_000, true], [3, -2_000, false]] as const) {
      deals.push(row(ticket, 2, 0, amount, Math.floor(Date.now() / 1000)));
      const before = [peak(), t.account.balance];
      t.account.balance += amount;
      if (open) await t.desk.request("/core/state", any, "GET"); else t.desk = t.make();
      await vi.advanceTimersByTimeAsync(20_000);
      await status(t); await status(t);
      // As far below it, in percent, as before.
      expect(peak() / t.account.balance).toBeCloseTo(before[0] / before[1], 9);
    }
  });

  it("asks for time when the balance changes with nothing behind it, then takes the safe side", async () => {
    const t = setUp({ rulebook: rule(-50), deals: [] });
    await status(t);
    t.account.balance = 9_000;
    expect((await refusal(t.desk.request("/core/one-click", any, "POST", buy()))).detail).toMatch(/does not show why yet/);
    await vi.advanceTimersByTimeAsync(121_000);
    await status(t);
    // Not known to be a withdrawal, so it is a loss.
    expect(JSON.parse(localStorage.getItem("desk")!)).toMatchObject({ peak: 10_000, mark: { unlisted: [{ amount: -1_000, before: 10_000 }] } });
    // It says what it saw and what can be done, until it is read.
    const said = async () => (await t.desk.request("/core/state", any, "GET") as any).warning;
    expect(await said()).toMatch(/went from 10000\.00 to 9000\.00 USD with no trade.*counted as a loss.*change a rule under Rules.*24 hours later/);
    await t.desk.request("/core/warning/read", any, "POST", {});
    expect(await said()).toBe("");
  });

  it("closes a trade when the history cannot be read, and opens none", async () => {
    const t = setUp({ rulebook: rule(-3) });
    t.account.positions.push(position());
    t.account.readable = false;
    expect((await refusal(t.desk.request("/core/one-click", any, "POST", buy()))).detail).toMatch(/could not be read/);
    const expected = { symbol: "XAUUSD", direction: "buy", volume: 0.1, entry: 2600, sl: 2590, tp: 0 };
    await t.desk.request("/core/execution/trade-action", any, "POST", { mutation_id: "c", ticket: 7, account: { login: 1, server: "Demo", currency: "USD" }, expected, operation: { action: "close" } });
    expect(t.sent).toHaveLength(1);
  });
});

describe("an order in several parts", () => {
  const legs = ["a", "b"].map((id, i) => ({ id, command: { type: "market", symbol: "XAUUSD", side: "buy", volume: 0.1, sl: 2590, tp: 2610 + i } }));
  const place = (t: ReturnType<typeof setUp>) => t.desk.request("/core/orders/plan", any, "POST", { id: "p", legs }) as Promise<any>;
  const left = async (t: ReturnType<typeof setUp>) => (await t.desk.request("/core/state", any, "GET") as any).unfinished;

  it("goes whole, once", async () => {
    const t = setUp();
    expect(await place(t)).toMatchObject({ ok: true, placed: 2 });
    expect(t.sent).toHaveLength(2);
    expect(await left(t)).toEqual([]);
  });

  it("says what is missing after the page is opened again, and waits to be told", async () => {
    for (const press of ["finish", "cancel"]) {
      localStorage.clear();
      const t = setUp();
      t.answer(() => t.sent.length === 1 ? placed({ order: "70" }) : placed({ status: 10019, order: "0", deal: "0" }));
      expect(await place(t)).toMatchObject({ ok: false, placed: 1, unknown: false });
      t.desk = t.make();
      const [u] = await left(t);
      expect(u.in_place).toHaveLength(1);
      expect(u.missing[0]).toMatch(/Buy 0\.1 lots of XAUUSD at the market, stop 2590, target 2611: not done/);
      await vi.advanceTimersByTimeAsync(60_000);
      expect(t.sent).toHaveLength(2);
      t.answer(() => placed({ order: "71" }));
      expect(await t.desk.request(`/core/orders/plan/p/${press}`, any, "POST", {})).toMatchObject({ ok: true });
      expect(t.sent).toHaveLength(press === "finish" ? 3 : 2);
      expect(await left(t)).toEqual([]);
    }
  });

  it("leaves nothing behind when the first is refused, and takes no linked orders", async () => {
    const t = setUp();
    t.answer(() => placed({ status: 10019, order: "0", deal: "0" }));
    expect(await place(t)).toMatchObject({ ok: false, placed: 0 });
    expect(await left(t)).toEqual([]);
    expect((await refusal(t.desk.request("/core/orders/plan", any, "POST", { id: "q", legs, link: true }))).detail).toMatch(/phone and desktop/);
  });
});

describe("orders", () => {
  it("sends an order with no stop when no rule asks for one, and adds none", async () => {
    const t = setUp();
    const r = await t.desk.request("/core/one-click", any, "POST", buy());
    expect(r).toMatchObject({ ok: true, price: 2600.2 });
    expect(t.sent).toHaveLength(1);
    expect(t.sent[0]).not.toMatchObject({ sl: expect.any(Number) });
  });

  it("refuses one with no stop when the trader's own rule asks for it", async () => {
    const t = setUp({ rulebook: [{ id: "stop", when: { event: "entry" }, limit: { metric: "has_stop", op: "is", value: 0 }, action: "refuse" }] });
    const e = await refusal(t.desk.request("/core/one-click", any, "POST", buy()));
    expect(e).toMatchObject({ status: 400, message: "invalid" });
    expect(e.detail).toMatch(/no stop/);
    expect(e.detail).not.toMatch(/^non-negotiable/);
    expect(t.sent).toHaveLength(0);
  });

  it("sends nothing until trading is switched on", async () => {
    const t = setUp({ armed: false });
    expect(await refusal(t.desk.request("/core/one-click", any, "POST", buy()))).toMatchObject({ status: 409, message: "not_armed" });
    await expect(t.desk.request("/core/arm", any, "POST", {})).rejects.toMatchObject({ message: "invalid" });
    await t.desk.request("/core/arm", any, "POST", { warning_read: true });
    await t.desk.request("/core/one-click", any, "POST", buy());
    expect(t.sent).toHaveLength(1);
  });

  it("asks about real money before arming a real account, and never arms a read-only login", async () => {
    const real = setUp({ armed: false, mode: "real" });
    await expect(real.desk.request("/core/arm", any, "POST", { warning_read: true })).rejects.toMatchObject({ detail: expect.stringMatching(/real money/) });
    const watching = setUp({ read_only: true });
    expect(watching.desk.isArmed).toBe(false);
    await expect(watching.desk.request("/core/arm", any, "POST", { warning_read: true })).rejects.toMatchObject({ detail: expect.stringMatching(/read-only/) });
  });

  it("never sends one order twice, also after the page is opened again", async () => {
    const t = setUp();
    const first = await t.desk.request("/core/one-click", any, "POST", buy());
    expect(await t.desk.request("/core/one-click", any, "POST", buy())).toEqual(first);
    expect(await t.make().request("/core/one-click", any, "POST", buy())).toEqual(first);
    expect(t.sent).toHaveLength(1);
  });

  it("says what the broker refused in words", async () => {
    const t = setUp();
    t.answer(() => placed({ status: 10018, order: "0", deal: "0" }));
    expect(await t.desk.request("/core/one-click", any, "POST", buy())).toMatchObject({ ok: false, retcode: 10018, error: expect.stringMatching(/closed/i) });
  });

  it("finds an order whose answer was lost by its own mark", async () => {
    const t = setUp();
    t.answer((c) => { t.account.positions.push(position({ ticket: 90, sl: 0, comment: (c as { comment?: string }).comment })); throw new Problem("The connection dropped."); });
    expect(await refusal(t.desk.request("/core/one-click", any, "POST", buy()))).toMatchObject({ message: "uncertain" });
    expect((await t.desk.request("/core/state", any, "GET") as any).engine.uncertain).toEqual(["web-1"]);
    expect(await t.desk.request("/core/one-click", any, "POST", buy())).toMatchObject({ ok: true, position: 90 });
    expect(t.sent).toHaveLength(1);
  });

  it("calls a lost order not placed only once the broker has had time and has no record", async () => {
    const t = setUp();
    t.answer(() => { throw new Problem("The connection dropped."); });
    await refusal(t.desk.request("/core/one-click", any, "POST", buy()));
    await vi.advanceTimersByTimeAsync(60_000);
    expect((await t.desk.request("/core/state", any, "GET") as any).engine.uncertain).toEqual(["web-1"]);
    await vi.advanceTimersByTimeAsync(90_000);
    expect((await t.desk.request("/core/state", any, "GET") as any).engine.uncertain).toEqual([]);
    expect(await t.desk.request("/core/one-click", any, "POST", buy())).toMatchObject({ ok: false, error: "Your broker has no record of it." });
    expect(t.sent).toHaveLength(1);
  });

  it("takes an answer that comes late", async () => {
    const t = setUp();
    t.answer(() => { throw new Problem("No answer yet."); });
    await refusal(t.desk.request("/core/one-click", any, "POST", buy()));
    t.late(placed());
    expect(await t.desk.request("/core/one-click", any, "POST", buy())).toMatchObject({ ok: true, deal: 71 });
  });

  it("does not send when it could not be written down first", async () => {
    const t = setUp();
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new DOMException("full", "QuotaExceededError"); });
    try { await expect(t.desk.request("/core/one-click", any, "POST", buy())).rejects.toBeTruthy(); } finally { vi.restoreAllMocks(); }
    expect(t.sent).toHaveLength(0);
  });

  it("does not send when the trader's rules could not be read", async () => {
    const t = setUp({ config: { read: async () => { throw new HubError(503, "unavailable"); } } });
    expect((await refusal(t.desk.request("/core/one-click", any, "POST", buy()))).detail).toMatch(/rules could not be read/);
    expect(t.sent).toHaveLength(0);
  });
});

describe("rules and settings", () => {
  const limit = { when: { event: "entry" }, limit: { metric: "trades_day", op: "max", value: 3 }, action: "refuse" };
  it("saves a new rule to the account, keeping another device's change", async () => {
    const t = setUp();
    await t.desk.request("/core/rulebook", any, "GET");
    t.saved.version = 9; t.saved.settings = { from_phone: 1 };
    await t.desk.request("/core/rulebook/rules", any, "POST", limit);
    expect(t.saved.version).toBe(10);
    expect(t.saved.rulebook).toHaveLength(1);
    expect(t.saved.settings).toMatchObject({ from_phone: 1 });
  });

  it("keeps waiting rule changes when the settings are saved, and leaves them out of the settings", async () => {
    const t = setUp({ settings: { rulebook_pending: [{ id: "x" }], one: 1 } });
    expect(await t.desk.request("/core/settings", any, "GET")).toEqual({ one: 1 });
    await t.desk.request("/core/settings", any, "PUT", { one: 2 });
    expect(t.saved.settings).toEqual({ one: 2, rulebook_pending: [{ id: "x" }] });
  });

  it("answers a save with the settings as they now are, as the apps' engine does", async () => {
    const { desk } = setUp({ settings: { account_risk_cap_pct: 2 } });
    expect(await desk.request("/settings", any, "PUT", { account_risk_cap_pct: 3, strategies: [] })).toEqual({ account_risk_cap_pct: 3, strategies: [] });
  });

  it("says plainly what only the apps do", async () => {
    await expect(setUp().desk.request("/core/copier/rules", any, "GET")).rejects.toThrow("This works in the phone and desktop apps, not in the browser.");
  });
});

it("ends its listeners and tells its owner once when the line drops", async () => {
  const t = setUp(), ended = vi.fn(), closed = vi.fn();
  t.desk.onClosed = closed;
  void t.desk.events(new AbortController().signal, () => undefined).then(ended);
  t.account.connected = false;
  await vi.advanceTimersByTimeAsync(4_100);
  expect(closed).toHaveBeenCalledTimes(1);
  expect(ended).toHaveBeenCalledTimes(1);
  expect(await t.desk.request("/status", any, "GET")).toMatchObject({ connected: false, account_id: null });
  await expect(t.desk.request("/core/state", any, "GET")).rejects.toThrow(/not connected/);
});

describe("the guardian", () => {
  it("is off until the trader sets one, and offers firms sized to the account", async () => {
    const { desk } = setUp();
    expect((await desk.request("/propguard", any, "GET")).rules).toBeNull();
    const { presets } = await desk.request("/propguard/presets", any, "GET");
    expect(presets.length).toBeGreaterThan(0);
  });

  it("keeps the starting balance when another firm is picked after a loss", async () => {
    const { desk } = setUp();
    const { presets } = await desk.request("/propguard/presets", any, "GET");
    const firm = presets.find((p: { enabled: boolean }) => p.enabled);
    await desk.request("/propguard", any, "PUT", { ...firm, initial_balance: 123456 });
    const again = await desk.request("/propguard/presets", any, "GET");
    expect(again.presets.map((p: { initial_balance: number }) => p.initial_balance)).toEqual(again.presets.map(() => 123456));
  });

  it("keeps the trader's own limits with the account's settings", async () => {
    const { desk, saved } = setUp({ settings: { account_risk_cap_pct: 2 } });
    const { presets } = await desk.request("/propguard/presets", any, "GET");
    const rules = presets[0].rules ?? presets[0];
    await desk.request("/propguard", any, "PUT", rules);
    expect(saved.settings).toMatchObject({ account_risk_cap_pct: 2, prop_guard: rules });
    expect((await desk.request("/propguard", any, "GET")).rules).toEqual(rules);
  });

  const own = { enabled: true, preset_name: "Custom", initial_balance: 10_000, max_daily_loss_pct: 0, max_total_drawdown_pct: 0, drawdown_kind: "static_initial", max_trade_risk_pct: 0, max_open_risk_pct: 0,
    consistency_cap_pct: 40, blocked_utc_hours: [], news_blackout_minutes: 0, hard_block: true, day_reset: "chicago",
    custom: { daily_loss: 500, total_loss: 1_000, trail_day_end: true, lock_at: 10_000, highest_day_end: 0 } };

  it("keeps limits in money and refuses an order that could break them", async () => {
    const { desk, sent } = setUp();
    await desk.request("/propguard", any, "PUT", own);
    const { rules: kept, status } = await desk.request("/propguard", any, "GET");
    expect(kept).toMatchObject({ day_reset: "chicago", custom: own.custom });
    expect(status).toMatchObject({ custom_limits: true, floor: 9_500 }); // today, the daily limit is the nearer one
    await refusal(desk.request("/core/one-click", any, "POST", buy({ sl: 2540 })));
    expect(sent).toHaveLength(0);
    await desk.request("/core/one-click", any, "POST", { ...buy({ sl: 2590 }), client_mutation_id: "web-2" });
    expect(sent).toHaveLength(1);
  });

  it("does not save limits that make no sense", async () => {
    const { desk, saved } = setUp();
    await refusal(desk.request("/propguard", any, "PUT", { ...own, custom: { ...own.custom, daily_loss: -5 } }));
    expect(saved.settings).not.toHaveProperty("prop_guard");
  });
});

describe("close everything", () => {
  const all = { kind: "emergency_flatten_and_disarm" };
  it("cancels what waits, closes what is open and disarms", async () => {
    const { desk, account, sent } = setUp();
    account.orders = [{ ticket: 9, symbol: "XAUUSD", side: "buy", type: "buy_limit", volume: 0.1, price_open: 2500, sl: 0, tp: 0, comment: "", magic: 0 }];
    account.positions = [position()];
    expect(await desk.request("/orders/batch", any, "POST", all)).toMatchObject({ closed: 1, cancelled: 1 });
    expect(sent).toHaveLength(2);
    expect(desk.isArmed).toBe(false);
  });

  it("leaves pretend money ready for the next order", async () => {
    const { desk, account } = setUp({ paper: true });
    account.positions = [position()];
    await desk.request("/orders/batch", any, "POST", all);
    expect(desk.isArmed).toBe(true);
  });

  it("works with the desk disarmed", async () => {
    const { desk, account, sent } = setUp({ armed: false });
    account.positions = [position()];
    await desk.request("/orders/batch", any, "POST", all);
    expect(sent).toHaveLength(1);
  });

  it("goes on past a refusal and names what is still open", async () => {
    const { desk, account, sent, answer } = setUp();
    account.positions = [position(), position({ ticket: 8 })];
    answer(() => (sent.length === 1 ? placed({ status: 10018 }) : placed()));
    const e = await desk.request("/orders/batch", any, "POST", all).then(() => null, (x: Error) => x);
    expect(`${e?.message} ${(e as HubError).detail ?? ""}`).toMatch(/1 of 2 were closed.*XAUUSD #7/);
    expect(sent).toHaveLength(2);
    expect(desk.isArmed).toBe(false);
  });
});
