// @vitest-environment node
/// <reference types="node" />
import {readFile} from 'node:fs/promises';
import {beforeAll, expect, it, vi} from 'vitest';
import {loadExecutionPolicy} from './policy';
import {computeChartStudy} from './studies';
beforeAll(async () => {await loadExecutionPolicy(Uint8Array.from(await readFile(new URL('./generated/talyon_core/talyon_core_bg.wasm', import.meta.url))));});
it('runs all five native studies locally with exact warmup', async () => {
  const fetch = vi.spyOn(globalThis, 'fetch');
  try {
    for (const kind of ['ema', 'sma'] satisfies ('ema' | 'sma')[]) expect((await computeChartStudy(kind, 3, [1,2,3,4,5])).values).toEqual([null,null,2,3,4]);
    const sd = (await computeChartStudy('stddev', 3, [1,2,3,4,5])).values;
    expect(sd.slice(0,2)).toEqual([null,null]); expect(sd[4]).toBeCloseTo(Math.sqrt(2/3),12);
    expect((await computeChartStudy('rsi',14,Array(20).fill(10))).values).toEqual([...Array(14).fill(null),...Array(6).fill(50)]);
    const macd = (await computeChartStudy('macd',14,Array.from({length:34},(_,i)=>i))).values;
    expect(macd.length).toBe(102); expect(macd.slice(0,25)).toEqual(Array(25).fill(null));
    expect(macd[25]).toBeCloseTo(7,10); expect(macd.slice(34,67)).toEqual(Array(33).fill(null));
    expect(macd[67]).toBeCloseTo(7,10); expect(macd[101]).toBeCloseTo(0,10);
    expect(fetch).not.toHaveBeenCalled();
  } finally {fetch.mockRestore();}
});
it('rejects invalid periods and price inputs before loading or dispatch', async () => {
  for (const period of [0,501,1.5,NaN]) await expect(computeChartStudy('ema',period,[1])).rejects.toThrow();
  for (const values of [[NaN],[Infinity],[1e101],Array(100001).fill(1)]) await expect(computeChartStudy('ema',14,values)).rejects.toThrow();
});
