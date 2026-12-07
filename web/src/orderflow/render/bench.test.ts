// @vitest-environment node
// Render cost per frame. With a recording context the numbers are the
// JavaScript cost of building each frame (what the main thread spends), not
// the browser's rasterising. Printed so a run shows them.
import { expect, it } from "vitest";
import { directionColours } from "../colour";
import { fixtureLines } from "../fixture";
import { decodeFrame, type HeatFrame, type TradesFrame } from "../frames";
import { OrderflowStore } from "../store";
import { drawCvd } from "./cvd";
import { nullCanvasFactory, nullContext } from "./fake-canvas";
import { HeatLayer } from "./heatmap";
import { drawOverlay } from "./overlay";
import { linearCoords } from "./surface";

function hour(): OrderflowStore {
  const s = new OrderflowStore();
  const lines = fixtureLines();
  const meta = decodeFrame(lines[0]);
  if (meta) s.push(meta);
  const t0 = 1_791_045_600_000;
  let seed = 7;
  const rnd = () => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed / 2147483648; };
  let mid = 8_480_000;
  for (let i = 0; i < 3600; i++) {
    mid += Math.round((rnd() - 0.5) * 300);
    const q = new Int32Array(600);
    for (let j = 0; j < 600; j++) q[j] = rnd() < 0.6 ? Math.floor(rnd() * 20000) : 0;
    const h: HeatFrame = { k: "heat", sym: "BTCUSD", t: t0 + i * 1000, d: 1000, tick: 100, p0: Math.round(mid / 100) * 100 - 30000, q, bb: mid - 1, ba: mid, bd: 100000, ad: 90000, lo: 200, hi: 18000 };
    s.push(h);
    const r = new Float64Array([mid - 100, Math.floor(rnd() * 3000), Math.floor(rnd() * 3000), mid, Math.floor(rnd() * 9000), 0, mid + 100, 0, Math.floor(rnd() * 3000)]);
    const tf: TradesFrame = { k: "trades", sym: "BTCUSD", t: h.t, d: 1000, tick: 100, r };
    s.push(tf);
    if (i % 60 === 59) s.push({ k: "bar", sym: "BTCUSD", t: t0 + (i - 59) * 1000, d: 60000, tick: 100, o: mid, h: mid + 500, l: mid - 500, c: mid, b: 100, s: 90, cvd: i, n: 50, f: 1, r: [[mid, 100, 90]] });
    if (i % 20 === 0) s.push({ k: "mark", sym: "BTCUSD", what: "iceberg", t: h.t, x: -1, p: mid, q: 20000, a: 0, r: "bid", lo: mid, hi: mid, n: 4 });
  }
  return s;
}

it("measures heatmap, overlay and delta-pane cost for an hour of data", () => {
  const store = hour();
  const meta = store.meta!;
  const colours = directionColours(true, true);
  const layer = new HeatLayer(nullCanvasFactory(), 4096, 1600);

  let t = performance.now();
  layer.sync(store, { fixed: null });
  const rebuildMs = performance.now() - t;

  // A live second: one new column.
  const last = store.heat.at(-1)!;
  t = performance.now();
  for (let i = 1; i <= 100; i++) {
    store.push({ ...last, t: last.t + i * 1000 });
    layer.sync(store, { fixed: null });
  }
  const appendMs = (performance.now() - t) / 100;

  const from = store.heat[0]!.t, to = store.heat.at(-1)!.t + 1000;
  const coords = linearCoords({ from, to, width: 1400, height: 700, lo: 84_000, hi: 85_600 });
  const screen = nullContext();
  const pane = nullContext();
  const toChart = (p: number) => p / 100;
  const frames = 200;
  const opts = { colours, offset: 0, decimals: 0, bubbleMin: 0.05, largeLot: 2, showMarks: { large_lot: true, sweep: true, stop_run: true, iceberg: true, absorption: true, pulled: true } };
  t = performance.now();
  for (let i = 0; i < frames; i++) {
    layer.draw(screen, coords, toChart, 60_000);
    drawOverlay(screen, coords, { meta, heat: store.heat, trades: store.trades, marks: store.marks }, opts);
    drawCvd(pane, coords, 1400, 140, { meta, bars: store.bars, heat: store.heat }, colours);
  }
  const frameMs = (performance.now() - t) / frames;

  // Decoding and storing the recorded frames.
  const lines = fixtureLines();
  t = performance.now();
  const s2 = new OrderflowStore();
  for (let k = 0; k < 20; k++) for (const l of lines) { const fr = decodeFrame(l); if (fr) s2.push(fr); }
  const ingestUs = ((performance.now() - t) / (20 * lines.length)) * 1000;

  const report = `order-flow render bench (JS cost, recording context): rebuild 3600 columns ${rebuildMs.toFixed(1)} ms; append one column ${appendMs.toFixed(3)} ms; full frame (heat + bubbles/lines/marks + delta pane, 1 h visible, 10,800 bubbles) ${frameMs.toFixed(2)} ms; decode+store ${ingestUs.toFixed(1)} µs per recorded frame`;
  console.log(report);
  expect(layer.painted).toBe(3600 + 100);
  // Generous bounds: this guards against a regression to redrawing everything.
  expect(appendMs).toBeLessThan(5);
  expect(frameMs).toBeLessThan(100);
});
