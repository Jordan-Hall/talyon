// @vitest-environment node
/// <reference types="node" />
// The real gd-core WASM: the shared order-flow studies on recorded bars, and
// the on-device engine with the COMEX gold preset.
import { readFile } from "node:fs/promises";
import { beforeAll, expect, it } from "vitest";
import { fixtureFrames } from "../orderflow/fixture";
import { decodeFrame, type BarFrame } from "../orderflow/frames";
import { footprint, mergeBars, OrderflowDeviceSession, volumeProfile } from "./orderflow";
import { loadExecutionPolicy } from "./policy";

beforeAll(async () => {
  await loadExecutionPolicy(Uint8Array.from(await readFile(new URL("./generated/talyon_core/talyon_core_bg.wasm", import.meta.url))));
});

const bars = (): BarFrame[] => {
  // The newest copy of each minute (the store keeps the same).
  const byT = new Map<number, BarFrame>();
  for (const f of fixtureFrames()) if (f.k === "bar") byT.set(f.t, f);
  return [...byT.values()];
};

it("runs footprint, profile and merge on recorded bars", async () => {
  const b = bars();
  expect(b.length).toBeGreaterThan(0);
  const fp = await footprint(b, { ratio_pct: 300, min_qty: 0, stack: 3 });
  expect(fp).toHaveLength(b.length);
  const cells = fp[0]!.cells;
  expect(cells.map((c) => c[0])).toEqual(b[0]!.r.map((r) => r[0]));
  expect(cells.every((c) => [-1, 0, 1].includes(c[3]))).toBe(true);
  expect(b[0]!.r.map((r) => r[0])).toContain(fp[0]!.poc);
  const p = await volumeProfile(b, b[0]!.tick, 70);
  const total = b.reduce((a, x) => a + x.r.reduce((s, r) => s + r[1] + r[2], 0), 0);
  expect(p.total).toBe(total);
  expect(p.poc).not.toBeNull();
  expect(p.val! <= p.poc! && p.poc! <= p.vah!).toBe(true);
  expect(p.developing_poc).toHaveLength(b.length);
  const merged = await mergeBars(b, 300_000, b[0]!.tick);
  expect(merged.reduce((a, x) => a + x.b + x.s, 0)).toBe(total);
});

it("runs the engine on the device with the COMEX gold preset", async () => {
  const s = await OrderflowDeviceSession.open({ preset: "comex_gold", symbol: "GCZ6" });
  try {
    const meta = decodeFrame(s.meta());
    expect(meta?.k).toBe("meta");
    const t0 = 1_791_045_600_000;
    s.push({ venue: 0, t: t0, snapshot: { bids: [[26499, 40], [26498, 30]], asks: [[26500, 5], [26501, 30]] } });
    s.push({ venue: 0, t: t0 + 200, trade: { p: 26500, q: 3, side: "buy" } });
    const out = s.advance(t0 + 61_000);
    const kinds = out.frames.map((f) => decodeFrame(f)?.k);
    expect(kinds).toContain("heat");
    expect(kinds).toContain("bar");
    const bar = out.frames.map((f) => decodeFrame(f)).find((f) => f?.k === "bar");
    expect(bar).toMatchObject({ b: 3, s: 0 });
  } finally {
    s.close();
  }
});
