// @vitest-environment node
import { describe, expect, it, vi } from "vitest";
import { fixtureFrames, fixtureLines } from "./fixture";
import type { BarFrame, HeatFrame, MarkFrame, Print } from "./frames";
import { OrderflowStore } from "./store";

const heat = (t: number, cells = 10): HeatFrame => ({
  k: "heat", sym: "BTCUSD", t, d: 1000, tick: 100, p0: 100_000, q: new Int32Array(cells).fill(1), bb: 100_400, ba: 100_500, bd: 0, ad: 0, lo: 1, hi: 10,
});
const bar = (t: number, f: 0 | 1, c: number): BarFrame => ({
  k: "bar", sym: "BTCUSD", t, d: 60000, tick: 100, o: 1, h: 2, l: 1, c, b: 1, s: 0, cvd: 1, n: 1, f, r: [[100, 1, 0]],
});
const mark = (t: number): MarkFrame => ({ k: "mark", sym: "BTCUSD", what: "large_lot", t, x: -1, p: 1, q: 1, a: 1, r: null, lo: 1, hi: 1, n: 1 });
const print = (ms: number): Print => ({ ms, venue: 0, side: 1, price: 1, lots: 1, fills: 1, levels: 1, low: 1, high: 1 });

describe("order-flow store", () => {
  it("takes the whole recording and keeps one bar per minute, the final one", () => {
    const s = new OrderflowStore();
    for (const f of fixtureFrames()) s.push(f);
    expect(s.live).toBe(true);
    expect(s.meta?.source).toBe("Exchange data");
    expect(s.heat).toHaveLength(new Set(fixtureFrames().filter((f) => f.k === "heat").map((f) => (f.k === "heat" ? f.t : 0))).size);
    expect(s.trades.length).toBeGreaterThan(0);
    // 14 copies of the 1-minute bar in progress, the last marked final.
    expect(s.bars).toHaveLength(1);
    expect(s.bars[0]).toMatchObject({ f: 1, c: 8483195, cvd: 687 });
    const count = (k: string) => fixtureLines().filter((l) => (l as { k?: string }).k === k).length;
    expect(s.marks).toHaveLength(count("mark"));
    expect(s.prints.length).toBeGreaterThanOrEqual(count("tape"));
    expect(s.dom?.r.length).toBeGreaterThan(0);
    expect(s.mid()).toBeGreaterThan(8_400_000);
  });

  it("replaces the bar in progress but never a final bar with a partial one", () => {
    const s = new OrderflowStore();
    s.push(bar(60000, 0, 5));
    s.push(bar(60000, 0, 6));
    expect(s.bars).toHaveLength(1);
    expect(s.bars[0]?.c).toBe(6);
    s.push(bar(60000, 1, 7));
    s.push(bar(60000, 0, 8));
    expect(s.bars[0]).toMatchObject({ f: 1, c: 7 });
    s.push(bar(0, 1, 1));
    expect(s.bars.map((b) => b.t)).toEqual([0, 60000]);
  });

  it("holds heat and trade columns under a hard byte limit, oldest out first", () => {
    const one = heat(0, 1000).q.byteLength + 128;
    const s = new OrderflowStore({ maxBytes: one * 10, maxBars: 10, maxMarks: 10, maxPrints: 10 });
    for (let i = 0; i < 50; i++) s.push(heat(i * 1000, 1000));
    expect(s.heat).toHaveLength(10);
    expect(s.heat[0]?.t).toBe(40_000);
    expect(s.usedBytes).toBeLessThanOrEqual(one * 10);
  });

  it("caps bars, marks and prints by count", () => {
    const s = new OrderflowStore({ maxBytes: 1 << 20, maxBars: 3, maxMarks: 4, maxPrints: 8 });
    for (let i = 0; i < 10; i++) { s.push(bar(i * 60000, 1, i)); s.push(mark(i)); s.push({ k: "tape", sym: "BTCUSD", p: [print(i), print(i + 0.5)] }); }
    expect(s.bars.map((b) => b.t)).toEqual([7 * 60000, 8 * 60000, 9 * 60000]);
    expect(s.marks.map((m) => m.t)).toEqual([6, 7, 8, 9]);
    expect(s.prints.length).toBeLessThanOrEqual(8 + 1);
    // An evicted mark can come back from history.
    s.push(mark(0));
    expect(s.marks.map((m) => m.t)).toEqual([6, 7, 8, 9]);
  });

  it("merges history without duplicates and lets live columns win", () => {
    const s = new OrderflowStore();
    for (let t = 5; t < 10; t++) s.push(heat(t * 1000));
    s.push(mark(7000));
    s.push({ k: "tape", sym: "BTCUSD", p: [print(7000), print(8000)] });
    const epoch = s.heatEpoch;
    const older = heat(6000); older.bb = 1;
    s.mergeHistory([
      ...[0, 1, 2, 3, 4, 5, 6].map((t) => (t === 6 ? older : heat(t * 1000))),
      mark(7000), mark(3000),
      { k: "tape", sym: "BTCUSD", p: [print(3000), print(7000)] },
      bar(0, 1, 1),
    ]);
    expect(s.heat.map((h) => h.t)).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8, 9].map((x) => x * 1000));
    expect(s.heat[6]?.bb).toBe(100_400); // live column kept
    expect(s.heatEpoch).toBeGreaterThan(epoch);
    expect(s.marks.map((m) => m.t)).toEqual([3000, 7000]);
    expect(s.prints.map((p) => p.ms)).toEqual([3000, 7000, 8000]);
    expect(s.bars).toHaveLength(1);
  });

  it("asks for history when the hub reports dropped frames", () => {
    const s = new OrderflowStore();
    const onGap = vi.fn();
    s.onGap = onGap;
    s.push(heat(4000));
    s.push({ k: "gap", sym: "BTCUSD", dropped: 9 });
    expect(onGap).toHaveBeenCalledWith(4000);
    expect(s.dropped).toBe(9);
    s.mergeHistory([]);
    expect(s.dropped).toBe(0);
  });

  it("appending a newer column extends; anything else rebuilds", () => {
    const s = new OrderflowStore();
    s.push(heat(1000));
    const e = s.heatEpoch;
    s.push(heat(2000));
    expect(s.heatEpoch).toBe(e);
    s.push(heat(1500));
    expect(s.heatEpoch).toBe(e + 1);
    s.reset();
    expect(s.heat).toHaveLength(0);
    expect(s.usedBytes).toBe(0);
  });
});
