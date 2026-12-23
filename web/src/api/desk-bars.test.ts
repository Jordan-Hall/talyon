import { expect, it, vi } from "vitest";
import { DeskBars } from "./desk-bars";

const START = Date.UTC(2025, 11, 1) / 1000, NOW = START + 3_600;
/** Two months of one candle a minute, the older one ending where the newer begins. */
function broker(offset = 0) {
  const read = vi.fn(async (_s: string, _y: number, month: number) => new Uint8Array([month]));
  const decode = (body: Uint8Array, _s: string, frame: number) => {
    const month = body[0], from = month === 12 ? START : START - 7_200, to = month === 12 ? NOW : START;
    if (month !== 12 && month !== 11) return { oldest: null, bars: [] };
    const bars: number[][] = [];
    for (let t = from; t < to; t += frame) bars.push([t, 1, 2, 0.5, 1.5, 10]);
    return { oldest: from + offset, bars };
  };
  return { read, bars: new DeskBars(read, decode, () => offset, () => NOW * 1000) };
}

it("reads further back only when more candles are asked for", async () => {
  const b = broker();
  expect(await b.bars.bars("XAUUSD", "M1", 30)).toHaveLength(30);
  expect(b.read).toHaveBeenCalledTimes(1);
  const older = await b.bars.bars("XAUUSD", "M1", 60, START);
  expect(older).toHaveLength(60);
  expect(older.at(-1)?.time).toBe(START - 60);
});

it("gives the same candles for one market in every timeframe, in order", async () => {
  const bars = await broker().bars.bars("XAUUSD", "M5", 30, undefined, true);
  expect(bars.map((x) => x.time)).toEqual([...bars.map((x) => x.time)].sort((x, y) => x - y));
  expect(new Set(bars.map((x) => x.time)).size).toBe(bars.length);
});

it("keeps the newest candle moving with live prices", async () => {
  const b = broker();
  await b.bars.bars("XAUUSD", "M1", 5);
  b.bars.tick("XAUUSD", 9, NOW * 1000 + 500);
  b.bars.tick("XAUUSD", 7, NOW * 1000 + 900);
  expect((await b.bars.bars("XAUUSD", "M1", 5)).at(-1)).toMatchObject({ time: NOW, open: 9, high: 9, low: 7, close: 7, volume: 2 });
});

it("reads again after prices stopped, rather than leave a gap", async () => {
  const b = broker();
  await b.bars.bars("XAUUSD", "M1", 5);
  b.bars.missed("XAUUSD");
  await b.bars.bars("XAUUSD", "M1", 5);
  expect(b.read).toHaveBeenCalledTimes(2);
});

it("refuses a timeframe it cannot build", async () => {
  await expect(broker().bars.bars("XAUUSD", "MN1", 5)).rejects.toThrow(/not available/);
});
