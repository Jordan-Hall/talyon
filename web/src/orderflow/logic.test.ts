// @vitest-environment node
import { describe, expect, it, vi } from "vitest";
import { footprint, mergeBars, OrderflowDeviceSession, OrderflowUnavailable, volumeProfile, kindBits, venueMask, type OrderflowModule } from "../wasm/orderflow";
import { fixtureFrames } from "./fixture";
import { barJson, type BarFrame, type DomFrame } from "./frames";
import { brokerSymbolFor, gateReason, ladderOrder, ladderRows, type TradeGate } from "./ladder";
import { Replay } from "./replay";
import { cleanSettings, DEFAULT_SETTINGS, loadSettings, saveSettings } from "./settings";

const meta = { pd: 2 } as const;

describe("ladder", () => {
  const dom: DomFrame = { k: "dom", sym: "BTCUSD", t: 0, tick: 100, bb: 8_482_999, ba: 8_483_001, r: [
    [8_483_100, 0, 40_000, 9, 1, 2, 0],
    [8_483_000, 0, 500, 3, 3, 0, 1],
    [8_482_900, 600, 0, 0, 7, 0, 0],
  ] };

  it("builds rows with traded volume, delta, best prices and large size", () => {
    const rows = ladderRows(dom, meta, -12.4, 20_000);
    expect(rows[0]).toMatchObject({ traded: 10, delta: 8, largeAsk: true, largeBid: false, bestAsk: false, bestBid: false });
    expect(rows[0]!.chart).toBeCloseTo(84_818.6, 6);
    expect(rows[1]).toMatchObject({ bestAsk: true });
    expect(rows[2]).toMatchObject({ bestBid: true, delta: -7 });
  });

  it("turns a click into a limit order at the broker price, or says why not", () => {
    const x = { meta, offset: -12.4, symbol: "BTCUSD.r", spec: { tick_size: 0.01, digits: 2 }, quote: { bid: 84_816.9, ask: 84_817.0 }, decimals: 0 };
    const buy = ladderOrder({ price: 8_482_900 }, "buy", x);
    expect(buy).toEqual({ ok: true, order: { symbol: "BTCUSD.r", kind: "buy_limit", price: 84_816.6, orderflowPrice: 8_482_900, words: "▲ Buy limit at 84,816.60 on your chart (order flow 84,829)" } });
    // At or above the ask a buy limit would fill at once: refused, not turned into a market order.
    const x2 = { ...x, quote: { bid: 84_816.0, ask: 84_816.2 } };
    const refused = ladderOrder({ price: 8_482_900 }, "buy", x2);
    expect(refused).toEqual({ ok: false, reason: "A buy limit must be below the ask (84,816.20). Use the order ticket for a market order." });
    const sell = ladderOrder({ price: 8_483_100 }, "sell", x);
    expect(sell.ok && sell.order.kind).toBe("sell_limit");
    expect(ladderOrder({ price: 8_482_000 }, "sell", x).ok).toBe(false);
  });

  it("refuses to trade unless connected, live, fresh and aligned", () => {
    const ok: TradeGate = { connected: true, aligned: true, quoteAgeMs: 500, venuesLive: true, replaying: false };
    expect(gateReason(ok)).toBeNull();
    expect(gateReason({ ...ok, connected: false })).toMatch(/Connect your MT5 account/);
    expect(gateReason({ ...ok, quoteAgeMs: 30_000 })).toMatch(/30 s old/);
    expect(gateReason({ ...ok, quoteAgeMs: null })).toMatch(/No price/);
    expect(gateReason({ ...ok, venuesLive: false })).toMatch(/not live/);
    expect(gateReason({ ...ok, aligned: false })).toMatch(/lining up/);
    expect(gateReason({ ...ok, replaying: true })).toMatch(/Replay/);
  });

  it("finds the broker's symbol", () => {
    expect(brokerSymbolFor("BTCUSD", ["XAUUSD", "BTCUSD"])).toBe("BTCUSD");
    expect(brokerSymbolFor("BTCUSD", ["XAUUSD", "BTCUSD.r"])).toBe("BTCUSD.r");
    expect(brokerSymbolFor("GC", ["XAUUSD+", "BTCUSD"])).toBe("XAUUSD+");
    expect(brokerSymbolFor("ETHUSD", ["XAUUSD"])).toBeNull();
  });
});

describe("replay", () => {
  it("plays history into its own store at the chosen speed", () => {
    const frames = fixtureFrames();
    const meta = frames[0]!;
    if (meta.k !== "meta") throw new Error("no meta");
    const body = frames.slice(2);
    const heatTimes = body.flatMap((f) => (f.k === "heat" ? [f.t] : []));
    const from = Math.min(...heatTimes), to = Math.max(...heatTimes) + 1000;
    const r = new Replay(body, meta, from, to);
    r.seek(from);
    r.play();
    r.tick(0);
    r.setSpeed(5);
    r.tick(1000); // 5 s of market
    expect(r.store.heat.every((h) => h.t <= from + 5000)).toBe(true);
    expect(r.store.heat.length).toBeGreaterThan(3);
    r.setSpeed(60);
    for (let w = 2000; r.playing && w < 2_000_000; w += 500) r.tick(w);
    expect(r.store.heat).toHaveLength(new Set(body.filter((f) => f.k === "heat").map((f) => (f.k === "heat" ? f.t : 0))).size);
    expect(r.playing).toBe(false);
    expect(r.progress).toBe(1);
    r.seek(from + 2000);
    expect(r.store.heat.length).toBeLessThan(4);
    expect(r.store.meta?.source).toBe("Exchange data");
  });
});

describe("shared studies through WASM", () => {
  const bars = fixtureFrames().filter((f): f is BarFrame => f.k === "bar").slice(-1);

  it("sends bars exactly as frames carry them and reads footprints back", async () => {
    const evaluate = vi.fn((input: string) => {
      const req = JSON.parse(input) as { op: string; bars: unknown[]; ratio_pct: number; stack: number; min_qty: number };
      expect(req).toMatchObject({ op: "footprint", ratio_pct: 300, stack: 3, min_qty: 0 });
      expect(req.bars).toEqual(bars.map(barJson));
      return JSON.stringify({ ok: true, bars: [{ poc: 8_482_500, max_volume: 10, max_abs_delta: 3, cells: [[8_482_500, 9, 1, 1]], stacks: [{ side: 1, low: 8_482_400, high: 8_482_600, levels: 3 }] }] });
    });
    const load = async (): Promise<OrderflowModule> => ({ evaluate_orderflow: evaluate });
    const out = await footprint(bars, { ratio_pct: 300, min_qty: 0, stack: 3 }, load);
    expect(out[0]).toMatchObject({ poc: 8_482_500, cells: [[8_482_500, 9, 1, 1]], stacks: [{ side: 1, levels: 3 }] });
  });

  it("reads profiles and merged bars, and refuses what the module refuses", async () => {
    const load = async (): Promise<OrderflowModule> => ({
      evaluate_orderflow: (input: string) => {
        const req = JSON.parse(input) as { op: string };
        if (req.op === "profile") return JSON.stringify({ ok: true, tick: 100, total: 12, poc: 200, val: 100, vah: 300, rows: [[100, 1, 2], [200, 5, 0], [300, 2, 2]], developing_poc: [200, null] });
        if (req.op === "merge") return JSON.stringify({ ok: true, bars: [{ t: 0, d: 300000, tick: 100, o: 1, h: 2, l: 1, c: 2, b: 3, s: 1, cvd: 2, n: 4, r: [[100, 3, 1]] }] });
        return JSON.stringify({ ok: false, error: "unknown op" });
      },
    });
    const p = await volumeProfile(bars, 100, 70, load);
    expect(p).toMatchObject({ poc: 200, val: 100, vah: 300, developing_poc: [200, null] });
    expect(p.rows[1]).toEqual([200, 5, 0]);
    const m = await mergeBars(bars, 300_000, 100, load);
    expect(m[0]).toMatchObject({ k: "bar", sym: "BTCUSD", d: 300000, r: [[100, 3, 1]] });
    await expect(volumeProfile(bars, 0, 70, load)).rejects.toThrow(/above zero/);
    const refusing = async (): Promise<OrderflowModule> => ({ evaluate_orderflow: () => JSON.stringify({ ok: false, error: "too many bars" }) });
    await expect(footprint(bars, { ratio_pct: 300, min_qty: 0, stack: 3 }, refusing)).rejects.toThrow(/too many bars/);
  });

  it("says plainly when the module predates order flow", async () => {
    const old = async (): Promise<OrderflowModule> => ({});
    await expect(footprint(bars, { ratio_pct: 300, min_qty: 0, stack: 3 }, old)).rejects.toBeInstanceOf(OrderflowUnavailable);
    await expect(OrderflowDeviceSession.open({}, old)).rejects.toBeInstanceOf(OrderflowUnavailable);
  });

  it("wraps the on-device engine", async () => {
    const calls: string[] = [];
    class FakeSession {
      constructor(cfg: string) { calls.push(`new ${cfg}`); }
      meta() { return '{"type":"orderflow","k":"meta"}'; }
      push(m: string) { calls.push(`push ${m}`); return '{"ok":true,"frames":[{"k":"heat"}],"resync":[2]}'; }
      advance(t: number) { calls.push(`advance ${typeof t}`); return '{"ok":true,"frames":[],"resync":[]}'; }
      set_view(mask: number, kinds: number) { calls.push(`view ${mask} ${kinds}`); }
      free() { calls.push("free"); }
    }
    const s = await OrderflowDeviceSession.open({ heat_ms: 1000 }, async () => ({ OrderflowSession: FakeSession }));
    expect(s.push({ venue: 0, t: 1, reset: true })).toEqual({ frames: [{ k: "heat" }], resync: [2] });
    s.advance(5);
    s.setView([0, 2], ["heat", "dom"]);
    s.close();
    expect(calls).toEqual(['new {"heat_ms":1000}', 'push {"venue":0,"t":1,"reset":true}', "advance number", "view 5 9", "free"]);
    expect(() => s.meta()).toThrow(/closed/);
    expect(kindBits(["status"])).toBe(64);
    expect(venueMask([1])).toBe(2);
  });
});

describe("settings", () => {
  it("keeps good fields, replaces bad ones, survives blocked storage", () => {
    const s = cleanSettings({ venues: [2, 0, 9, 0], heatRes: 5000, ratioPct: 5, fpsCap: 45, marks: { iceberg: false, nonsense: true }, colourBlind: false });
    expect(s.venues).toEqual([0, 2]);
    expect(s.heatRes).toBe(5000);
    expect(s.ratioPct).toBe(DEFAULT_SETTINGS.ratioPct);
    expect(s.fpsCap).toBe(60);
    expect(s.marks.iceberg).toBe(false);
    expect(s.marks.sweep).toBe(true);
    expect(s.colourBlind).toBe(false);
    expect(cleanSettings({ venues: [] }).venues).toEqual([0, 1, 2]);
    const store = new Map<string, string>();
    const storage = { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v) };
    expect(saveSettings(7, { ...DEFAULT_SETTINGS, bubbleMin: 0.5 }, storage)).toBe(true);
    expect(loadSettings(7, storage).bubbleMin).toBe(0.5);
    expect(loadSettings(8, storage).bubbleMin).toBe(DEFAULT_SETTINGS.bubbleMin);
    const blocked = { getItem: () => { throw new Error("blocked"); }, setItem: () => { throw new Error("blocked"); } };
    expect(loadSettings(7, blocked)).toEqual(cleanSettings(null));
    expect(saveSettings(7, DEFAULT_SETTINGS, blocked)).toBe(false);
    expect(loadSettings(7, { getItem: () => "{broken" })).toEqual(cleanSettings(null));
  });
});
