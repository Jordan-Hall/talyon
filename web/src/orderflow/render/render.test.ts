// @vitest-environment node
import { describe, expect, it } from "vitest";
import { buildLut, directionColours, heatIndex, IS_LITTLE_ENDIAN } from "../colour";
import { fixtureFrames } from "../fixture";
import type { BarFrame, HeatFrame, MetaFrame } from "../frames";
import { OrderflowStore } from "../store";
import { drawCvd } from "./cvd";
import { fakeCanvasFactory, fakeContext } from "./fake-canvas";
import { drawFootprint } from "./footprint";
import { HeatLayer } from "./heatmap";
import { FrameLoop, type Scheduler } from "./loop";
import { bubbleRadius, drawOverlay, hitAt } from "./overlay";
import { drawProfile } from "./profile";
import { linearCoords } from "./surface";

const colours = directionColours(true, true);

function loaded(): { store: OrderflowStore; meta: MetaFrame } {
  const store = new OrderflowStore();
  for (const f of fixtureFrames()) store.push(f);
  return { store, meta: store.meta! };
}

function coordsFor(store: OrderflowStore) {
  const from = store.heat[0]!.t - 1000, to = store.heat.at(-1)!.t + 2000;
  return linearCoords({ from, to, width: 800, height: 400, lo: 84_700, hi: 84_960 });
}

const toChart = (pd: number) => (p: number) => p / 10 ** pd;

/** Runs of 1 s columns with no missing second and no crossing of a `split` boundary. */
function expectedRuns(heat: readonly HeatFrame[], split: number): number[] {
  const runs: number[] = [];
  heat.forEach((h, i) => {
    const prev = heat[i - 1];
    if (prev && prev.t + prev.d === h.t && Math.floor(prev.t / split) === Math.floor(h.t / split)) runs[runs.length - 1]!++;
    else runs.push(1);
  });
  return runs;
}

describe("heatmap layer", () => {
  it("colours each column once into the offscreen grid and blits runs", () => {
    const { store, meta } = loaded();
    const f = fakeCanvasFactory();
    const layer = new HeatLayer(f.make, 256, 800);
    layer.sync(store, { fixed: null });
    const n = store.heat.length;
    expect(n).toBeGreaterThan(3);
    expect(layer.painted).toBe(n);
    const grid = f.made[0]!.ctx;
    expect(grid.count("putImageData")).toBe(n);
    const screen = fakeContext();
    // One blit per run of consecutive seconds within a candle.
    const minuteRuns = expectedRuns(store.heat, 60_000);
    expect(layer.draw(screen, coordsFor(store), toChart(meta.pd), 60_000)).toBe(minuteRuns.length);
    const blit = screen.calls.find((c) => c.name === "drawImage")!;
    expect(blit.args.slice(1, 5)).toEqual([0, 0, minuteRuns[0], 800]);
    expect(layer.draw(fakeContext(), coordsFor(store), toChart(meta.pd), 5000)).toBe(expectedRuns(store.heat, 5000).length);
  });

  it("extends by one column when a newer second arrives, rebuilds when history fills in", () => {
    const { store } = loaded();
    const layer = new HeatLayer(fakeCanvasFactory().make, 256, 800);
    layer.sync(store, { fixed: null });
    const n = store.heat.length;
    const last = store.heat.at(-1)!;
    store.push({ ...last, t: last.t + 1000 });
    layer.sync(store, { fixed: null });
    expect(layer.painted).toBe(n + 1);
    store.mergeHistory([{ ...last, t: store.heat[0]!.t - 1000 }]);
    layer.sync(store, { fixed: null });
    expect(layer.painted).toBe(n + 1 + (n + 2));
    // Changing the colour scale recolours everything.
    layer.sync(store, { fixed: { lo: 10, hi: 1000 } });
    expect(layer.painted).toBe(n + 1 + 2 * (n + 2));
  });

  it("puts the LUT colour of each cell in the right row", () => {
    const h: HeatFrame = { k: "heat", sym: "BTCUSD", t: 0, d: 1000, tick: 100, p0: 10_000, q: Int32Array.from([0, 5, 1000]), bb: 0, ba: 0, bd: 0, ad: 0, lo: 10, hi: 1000 };
    const store = new OrderflowStore();
    store.push(h);
    const f = fakeCanvasFactory();
    const layer = new HeatLayer(f.make, 8, 10);
    layer.sync(store, { fixed: null });
    const img = f.made[0]!.ctx.calls.find((c) => c.name === "putImageData")!.args[0] as ImageData;
    const px = new Uint32Array(img.data.buffer);
    const lut = buildLut(IS_LITTLE_ENDIAN);
    // Rows run top (high price) to bottom; the grid is centred on the column.
    const nonZero = [...px.entries()].filter(([, v]) => v !== 0);
    expect(nonZero.map(([, v]) => v)).toEqual([lut[heatIndex(1000, 10, 1000)], lut[heatIndex(5, 10, 1000)]]);
    expect(nonZero[0]![0]).toBe(nonZero[1]![0] - 1);
  });

  it("rebuilds when it is handed another store with the same epoch (live, then replay)", () => {
    const { store: live } = loaded();
    const layer = new HeatLayer(fakeCanvasFactory().make, 256, 800);
    layer.sync(live, { fixed: null });
    const before = layer.painted;
    const replay = new OrderflowStore();
    for (const h of live.heat.slice(0, 3)) replay.push({ ...h, t: h.t - 3_600_000 });
    expect(replay.heatEpoch).toBe(live.heatEpoch);
    layer.sync(replay, { fixed: null });
    expect(layer.painted).toBe(before + 3);
  });

  it("re-centres when price walks off the grid", () => {
    const store = new OrderflowStore();
    const col = (t: number, p0: number): HeatFrame => ({ k: "heat", sym: "BTCUSD", t, d: 1000, tick: 100, p0, q: new Int32Array(10).fill(50), bb: 0, ba: 0, bd: 0, ad: 0, lo: 10, hi: 100 });
    store.push(col(0, 0));
    const layer = new HeatLayer(fakeCanvasFactory().make, 16, 40);
    layer.sync(store, { fixed: null });
    store.push(col(1000, 100 * 30));
    layer.sync(store, { fixed: null });
    // One failed append, then a rebuild of both columns.
    expect(layer.painted).toBe(3);
  });
});

describe("overlay", () => {
  it("draws bubbles, best bid and ask with words, and marks with shapes and words", () => {
    const { store, meta } = loaded();
    const ctx = fakeContext();
    const hits = drawOverlay(ctx, coordsFor(store), { meta, heat: store.heat, trades: store.trades, marks: store.marks }, {
      colours, offset: 0, decimals: 0, bubbleMin: 0, largeLot: 2,
      showMarks: { large_lot: true, sweep: true, stop_run: true, iceberg: true, absorption: true, pulled: false },
    });
    const texts = ctx.texts();
    expect(texts.some((t) => t.startsWith("Best bid "))).toBe(true);
    expect(texts.some((t) => t.startsWith("Best ask "))).toBe(true);
    expect(texts.filter((t) => t === "Stop run")).toHaveLength(2);
    expect(texts).not.toContain("Pulled");
    expect(ctx.count("arc")).toBeGreaterThan(5);
    expect(hits.some((h) => /^Stop run: [▲▼]/.test(h.text()))).toBe(true);
    expect(hits.some((h) => /^▲ Mostly bought: .* BTC at 84,8\d\d$/.test(h.text()))).toBe(true);
    const h = hits[0]!;
    expect(hitAt(hits, h.x + 1, h.y)).not.toBeNull();
    expect(hitAt(hits, -500, -500)).toBeNull();
  });

  it("filters bubbles under the minimum and sizes them by area", () => {
    const { store, meta } = loaded();
    const ctx = fakeContext();
    drawOverlay(ctx, coordsFor(store), { meta, heat: [], trades: store.trades, marks: [] }, {
      colours, offset: 0, decimals: 0, bubbleMin: 1000, largeLot: 2, showMarks: { large_lot: true, sweep: true, stop_run: true, iceberg: true, absorption: true, pulled: true },
    });
    expect(ctx.count("arc")).toBe(0);
    expect(bubbleRadius(2, 2)).toBe(14);
    expect(bubbleRadius(8, 2)).toBeCloseTo(28, 6);
  });
});

describe("panes and views", () => {
  it("draws the delta pane with the cumulative delta in words", () => {
    const { store, meta } = loaded();
    const ctx = fakeContext();
    const r = drawCvd(ctx, coordsFor(store), 800, 120, { meta, bars: store.bars, heat: store.heat }, colours);
    expect(r.cvd).toBe(687);
    expect(ctx.texts()).toContain("Cumulative delta +0.069 BTC");
    expect(ctx.texts()).toContain("▲ Bids heavier");
  });

  it("draws footprint cells in each mode, with imbalances and stacks marked", () => {
    const { store, meta } = loaded();
    const bar = store.bars[0]!;
    const base = { meta, bars: [bar] as BarFrame[], offset: 0, decimals: 0, colours };
    const ba = fakeContext();
    expect(drawFootprint(ba, 600, 400, { ...base, analysis: null, mode: "bidask" })).toBe(1);
    expect(ba.texts().some((t) => / × /.test(t))).toBe(true);
    const delta = fakeContext();
    drawFootprint(delta, 600, 400, { ...base, analysis: null, mode: "delta" });
    expect(delta.texts().some((t) => /^[+−]/.test(t))).toBe(true);
    const [p0] = bar.r[0]!;
    const imb = fakeContext();
    drawFootprint(imb, 600, 400, { ...base, mode: "imbalance", analysis: [{ poc: p0, max_volume: 1, max_abs_delta: 1, cells: [[p0, 1, 0, 1]], stacks: [{ side: 1, low: p0, high: p0, levels: 3 }] }] });
    expect(imb.texts().some((t) => t.endsWith("▲"))).toBe(true);
    expect(imb.texts()).toContain("▲ stack 3");
  });

  it("draws the profile with POC and value area in words", () => {
    const { meta } = loaded();
    const ctx = fakeContext();
    const rows = drawProfile(ctx, 600, 300, {
      meta, offset: 0, decimals: 0, colours,
      profile: { tick: 100, total: 30, poc: 8_482_500, val: 8_482_400, vah: 8_482_600, rows: [[8_482_400, 5, 5], [8_482_500, 10, 2], [8_482_600, 1, 7]], developing_poc: [8_482_500] },
    });
    expect(rows).toBe(3);
    expect(ctx.texts()).toEqual(expect.arrayContaining(["POC 84,825", "Value high 84,826", "Value low 84,824"]));
  });
});

describe("frame loop", () => {
  function scheduler() {
    let now = 0;
    const queue: ((n: number) => void)[] = [];
    const s: Scheduler = { request: (cb) => queue.push(cb), cancel: () => undefined, now: () => now };
    return { s, step(ms: number) { now += ms; const q = queue.splice(0); for (const cb of q) cb(now); }, pending: () => queue.length };
  }

  it("draws once per frame however often it is invalidated, never above the cap", () => {
    const sch = scheduler();
    let draws = 0;
    const loop = new FrameLoop(() => { draws++; }, 30, sch.s);
    loop.invalidate(); loop.invalidate(); loop.invalidate();
    sch.step(16);
    expect(draws).toBe(1);
    loop.invalidate();
    sch.step(16); // too soon for 30 fps
    expect(draws).toBe(1);
    sch.step(16);
    expect(draws).toBe(2);
    sch.step(16);
    expect(draws).toBe(2); // nothing dirty
    loop.setCap(60);
    loop.invalidate();
    sch.step(17);
    expect(draws).toBe(3);
    loop.stop();
    loop.invalidate();
    sch.step(100);
    expect(draws).toBe(3);
  });
});
