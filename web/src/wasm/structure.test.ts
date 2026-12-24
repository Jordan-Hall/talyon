// @vitest-environment node
/// <reference types="node" />
import { readFile } from 'node:fs/promises';
import { beforeAll, expect, it } from 'vitest';
import { loadExecutionPolicy } from './policy';
import { computeMarketStructure, type StructureCandle } from './structure';

beforeAll(async () => {
  await loadExecutionPolicy(Uint8Array.from(await readFile(new URL('./generated/talyon_core/talyon_core_bg.wasm', import.meta.url))));
});

function walk(n: number): StructureCandle[] {
  let seed = 12345, price = 2000;
  const next = () => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed / 2147483648; };
  const out: StructureCandle[] = [];
  for (let i = 0; i < n; i++) {
    const open = price, drift = Math.floor(i / 30) % 2 === 0 ? 0.6 : -0.6;
    const close = open + drift + (next() - 0.5) * 6;
    out.push({ time: 1_700_000_000 + i * 60, open, close, high: Math.max(open, close) + next() * 2, low: Math.min(open, close) - next() * 2 });
    price = close;
  }
  return out;
}

it('runs the shared Rust study and finds swings and breaks', async () => {
  const events = await computeMarketStructure(walk(240));
  const kinds = new Set(events.map((e) => e.kind));
  for (const k of ['swing_high', 'swing_low', 'bos'] as const) expect(kinds.has(k)).toBe(true);
  for (const e of events) {
    expect(e.known_at).toBeGreaterThanOrEqual(e.index);
    if (e.kind === 'swing_high' || e.kind === 'swing_low') expect(e.known_at).toBe(e.index + 2);
  }
});

it('a truncated window yields exactly the events already known: no look-ahead', async () => {
  const bars = walk(240);
  const full = await computeMarketStructure(bars);
  for (const k of [1, 17, 60, 121, 200, 239]) {
    const prefix = await computeMarketStructure(bars.slice(0, k));
    expect(prefix).toEqual(full.filter((e) => e.known_at < k));
  }
});

it('refuses bad candles and settings before or inside the module', async () => {
  const bars = walk(10);
  await expect(computeMarketStructure(bars, { left: 0, right: 2, order_blocks: true })).rejects.toThrow();
  await expect(computeMarketStructure([bars[1]!, bars[0]!])).rejects.toThrow();
  await expect(computeMarketStructure([{ ...bars[0]!, low: bars[0]!.high + 1 }])).rejects.toThrow();
  expect(await computeMarketStructure([])).toEqual([]);
});
